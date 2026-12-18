use crate::config::AppConfig;
use crate::metrics::AppMetrics;
use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use base64::Engine;
use hmac::{Hmac, Mac};
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, DecodingKey, Validation};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use shared::{ApiError, AuthContext, Permission, Role};
use sqlx::{PgPool, Postgres, Transaction};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BetterAuthJwtClaims {
    pub sub: String,
    pub email: Option<String>,
    pub sid: Option<String>,
    pub active_organization_id: Option<String>,
    pub exp: usize,
    pub iss: Option<String>,
    pub aud: Option<serde_json::Value>,
}

#[derive(Clone)]
pub struct JwksVerifier {
    jwks_url: String,
    issuer: String,
    audience: String,
    cache: Arc<RwLock<Option<(JwkSet, Instant)>>>,
    client: reqwest::Client,
    cache_ttl: Duration,
}

impl JwksVerifier {
    pub fn new(jwks_url: String, issuer: String, audience: String) -> Self {
        Self {
            jwks_url,
            issuer,
            audience,
            cache: Arc::new(RwLock::new(None)),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default(),
            cache_ttl: Duration::from_secs(300),
        }
    }

    /// Allows injecting a static JwkSet in automated tests without external HTTP calls.
    pub async fn seed_static_jwks(&self, jwks: JwkSet) {
        let mut guard = self.cache.write().await;
        *guard = Some((jwks, Instant::now()));
    }

    async fn get_jwks(&self, force_refresh: bool) -> Result<JwkSet, ApiError> {
        if !force_refresh {
            let guard = self.cache.read().await;
            if let Some((jwks, fetched_at)) = &*guard {
                if fetched_at.elapsed() < self.cache_ttl {
                    return Ok(jwks.clone());
                }
            }
        }

        let res = self
            .client
            .get(&self.jwks_url)
            .send()
            .await
            .map_err(|e| ApiError::Unauthorized(format!("JWKS fetch failed: {e}")))?;

        if !res.status().is_success() {
            return Err(ApiError::Unauthorized(format!(
                "JWKS endpoint returned HTTP {}",
                res.status()
            )));
        }

        let jwks: JwkSet = res
            .json()
            .await
            .map_err(|e| ApiError::Unauthorized(format!("Invalid JWKS payload: {e}")))?;

        let mut guard = self.cache.write().await;
        *guard = Some((jwks.clone(), Instant::now()));
        Ok(jwks)
    }

    pub async fn verify(&self, token: &str) -> Result<BetterAuthJwtClaims, ApiError> {
        let header = decode_header(token)
            .map_err(|_| ApiError::Unauthorized("Malformed JWT header".to_string()))?;

        let mut jwks = self.get_jwks(false).await?;
        let jwk = if let Some(ref kid) = header.kid {
            match jwks.find(kid) {
                Some(k) => k.clone(),
                None => {
                    // Key rotation miss: refresh JWKS once
                    jwks = self.get_jwks(true).await?;
                    jwks.find(kid)
                        .ok_or_else(|| ApiError::Unauthorized("Unknown signing key id".to_string()))?
                        .clone()
                }
            }
        } else {
            jwks.keys
                .first()
                .ok_or_else(|| ApiError::Unauthorized("Empty JWKS keyset".to_string()))?
                .clone()
        };

        let decoding_key = DecodingKey::from_jwk(&jwk)
            .map_err(|_| ApiError::Unauthorized("Unsupported JWK algorithm".to_string()))?;

        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&self.audience]);
        validation.validate_exp = true;

        let data = decode::<BetterAuthJwtClaims>(token, &decoding_key, &validation)
            .map_err(|e| ApiError::Unauthorized(format!("Invalid or expired token: {e}")))?;

        Ok(data.claims)
    }
}

/// Authoritative server-side trait resolving session, org membership, role, and warehouse scoping.
#[async_trait::async_trait]
pub trait AuthRepository: Send + Sync {
    async fn resolve_membership(
        &self,
        user_id: &str,
        session_id: Option<&str>,
        requested_org_id: Option<Uuid>,
        jwt_active_org_id: Option<Uuid>,
    ) -> Result<(Uuid, Role, Vec<Uuid>), ApiError>;
}

pub struct PgAuthRepository {
    pub pool: PgPool,
}

#[async_trait::async_trait]
impl AuthRepository for PgAuthRepository {
    async fn resolve_membership(
        &self,
        user_id: &str,
        session_id: Option<&str>,
        requested_org_id: Option<Uuid>,
        jwt_active_org_id: Option<Uuid>,
    ) -> Result<(Uuid, Role, Vec<Uuid>), ApiError> {
        // 1. If session ID is included in JWT, verify the session has not been revoked or expired.
        let mut session_active_org: Option<String> = None;
        if let Some(sid) = session_id {
            let row: Option<(Option<String>, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
                r#"SELECT "activeOrganizationId", "expiresAt" FROM "session" WHERE id = $1 AND "userId" = $2"#,
            )
            .bind(sid)
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(anyhow::Error::from)?;

            let (active_org, expires_at) = row.ok_or_else(|| {
                ApiError::Unauthorized("Session has been revoked or does not exist".to_string())
            })?;
            if expires_at <= chrono::Utc::now() {
                return Err(ApiError::Unauthorized("Session has expired".to_string()));
            }
            session_active_org = active_org;
        }

        // 2. Determine target organization (requested header -> session -> JWT claim -> single membership).
        let target_org_id = if let Some(org_id) = requested_org_id {
            org_id
        } else if let Some(ref s_org) = session_active_org {
            Uuid::parse_str(s_org).map_err(|_| {
                ApiError::Forbidden("Invalid active organization identifier".to_string())
            })?
        } else if let Some(j_org) = jwt_active_org_id {
            j_org
        } else {
            let first_org: Option<(String,)> = sqlx::query_as(
                r#"SELECT "organizationId" FROM "member" WHERE "userId" = $1 ORDER BY "createdAt" ASC LIMIT 1"#,
            )
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(anyhow::Error::from)?;

            let (org_str,) = first_org.ok_or_else(|| {
                ApiError::Forbidden("User is not a member of any organization".to_string())
            })?;
            Uuid::parse_str(&org_str)
                .map_err(|_| ApiError::Forbidden("Invalid organization UUID".to_string()))?
        };

        // 3. Authoritative role lookup in PostgreSQL `member` table (never trust client-supplied roles!).
        let member_row: Option<(String,)> = sqlx::query_as(
            r#"SELECT role FROM "member" WHERE "organizationId" = $1 AND "userId" = $2"#,
        )
        .bind(target_org_id.to_string())
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(anyhow::Error::from)?;

        let (role_str,) = member_row.ok_or_else(|| {
            ApiError::Forbidden("User is not a member of the requested organization".to_string())
        })?;
        let role = Role::parse(&role_str)
            .ok_or_else(|| ApiError::Forbidden(format!("Unrecognized role '{role_str}'")))?;

        // 4. Fetch explicit warehouse-level access scope if role is warehouse-scoped.
        let allowed_warehouses: Vec<Uuid> = if role.has_org_wide_warehouse_access() {
            vec![]
        } else {
            let rows: Vec<(Uuid,)> = sqlx::query_as(
                r#"SELECT warehouse_id FROM warehouse_access WHERE organization_id = $1 AND user_id = $2"#,
            )
            .bind(target_org_id)
            .bind(user_id)
            .fetch_all(&self.pool)
            .await
            .map_err(anyhow::Error::from)?;
            rows.into_iter().map(|(w,)| w).collect()
        };

        Ok((target_org_id, role, allowed_warehouses))
    }
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub pool: PgPool,
    pub jwks: JwksVerifier,
    pub auth_repo: Arc<dyn AuthRepository>,
    pub metrics: Arc<AppMetrics>,
    pub http_client: reqwest::Client,
}

/// Authenticated Axum extractor injecting server-verified `AuthContext`.
#[derive(Debug, Clone)]
pub struct AuthUser(pub AuthContext);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let auth_header = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::Unauthorized("Missing Authorization header".to_string()))?;

        let token = auth_header
            .strip_prefix("Bearer ")
            .ok_or_else(|| ApiError::Unauthorized("Expected Bearer token".to_string()))?;

        let claims = state.jwks.verify(token).await?;

        let requested_org_id = match parts
            .headers
            .get("X-Organization-Id")
            .and_then(|v| v.to_str().ok())
        {
            Some(raw) if !raw.trim().is_empty() => Some(
                Uuid::parse_str(raw.trim()).map_err(|_| {
                    ApiError::Validation("Invalid X-Organization-Id UUID".to_string())
                })?,
            ),
            _ => None,
        };

        let jwt_active_org_id = claims
            .active_organization_id
            .as_deref()
            .and_then(|s| Uuid::parse_str(s).ok());

        let (organization_id, role, allowed_warehouse_ids) = state
            .auth_repo
            .resolve_membership(
                &claims.sub,
                claims.sid.as_deref(),
                requested_org_id,
                jwt_active_org_id,
            )
            .await?;

        let request_id = parts
            .headers
            .get("X-Request-Id")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("unknown")
            .to_string();

        Ok(AuthUser(AuthContext {
            user_id: claims.sub,
            email: claims.email,
            session_id: claims.sid,
            organization_id,
            role,
            allowed_warehouse_ids,
            request_id,
        }))
    }
}

pub fn require_permission(ctx: &AuthContext, perm: Permission) -> Result<(), ApiError> {
    if !ctx.has_permission(perm) {
        return Err(ApiError::Forbidden(format!(
            "Role '{}' lacks required permission '{:?}'",
            ctx.role.as_str(),
            perm
        )));
    }
    Ok(())
}

pub fn require_warehouse_access(ctx: &AuthContext, warehouse_id: Uuid) -> Result<(), ApiError> {
    if !ctx.can_access_warehouse(warehouse_id) {
        return Err(ApiError::Forbidden(format!(
            "User '{}' does not have access to warehouse {}",
            ctx.user_id, warehouse_id
        )));
    }
    Ok(())
}

/// Begins a PostgreSQL transaction and sets transaction-local RLS context variables.
pub async fn begin_tenant_tx<'a>(
    pool: &'a PgPool,
    ctx: &AuthContext,
) -> Result<Transaction<'a, Postgres>, ApiError> {
    let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
    sqlx::query("SELECT set_config('app.current_org_id', $1, true), set_config('app.current_user_id', $2, true)")
        .bind(ctx.organization_id.to_string())
        .bind(&ctx.user_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    Ok(tx)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RealtimeTicketClaims {
    pub sub: String,
    pub org: Uuid,
    pub wh: Uuid,
    pub role: String,
    pub exp: i64,
    pub jti: Uuid,
}

/// Signs a short-lived (60s) HMAC-SHA256 WebSocket connection ticket (`base64url(payload).base64url(sig)`).
pub fn sign_realtime_ticket(
    secret: &str,
    ctx: &AuthContext,
    warehouse_id: Uuid,
) -> Result<(String, chrono::DateTime<chrono::Utc>), ApiError> {
    let expires_at = chrono::Utc::now() + chrono::Duration::seconds(60);
    let claims = RealtimeTicketClaims {
        sub: ctx.user_id.clone(),
        org: ctx.organization_id,
        wh: warehouse_id,
        role: ctx.role.as_str().to_string(),
        exp: expires_at.timestamp(),
        jti: Uuid::now_v7(),
    };
    let payload_json = serde_json::to_vec(&claims).map_err(anyhow::Error::from)?;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let payload_b64 = b64.encode(payload_json);

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("Invalid HMAC secret")))?;
    mac.update(payload_b64.as_bytes());
    let sig_b64 = b64.encode(mac.finalize().into_bytes());

    Ok((format!("{payload_b64}.{sig_b64}"), expires_at))
}

/// Verifies HMAC-SHA256 signature on internal Worker -> Rust API requests.
pub fn verify_internal_hmac(secret: &str, signature_hex: &str, body: &[u8]) -> bool {
    let Ok(sig_bytes) = hex::decode(signature_hex.trim()) else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&sig_bytes).is_ok()
}

/// Signs an outbound Rust API -> Realtime Worker request body using HMAC-SHA256 hex.
pub fn sign_internal_hmac(secret: &str, body: &[u8]) -> Result<String, anyhow::Error> {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())?;
    mac.update(body);
    Ok(hex::encode(mac.finalize().into_bytes()))
}
