use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use base64::Engine;
use jsonwebtoken::{jwk::JwkSet, Algorithm, EncodingKey, Header};
use rust_api::auth::{AppState, AuthRepository, JwksVerifier};
use rust_api::config::AppConfig;
use rust_api::metrics::AppMetrics;
use rust_api::openapi::build_openapi_and_router;
use serde::Serialize;
use shared::{ApiError, Role};
use sqlx::postgres::PgPoolOptions;
use std::collections::HashMap;
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

// Deterministic 2048-bit RSA test private key generated solely for unit/integration test JWT signing.
// Not used anywhere in production.
#[derive(Clone)]
struct StubAuthRepo {
    memberships: HashMap<(String, Uuid), (Role, Vec<Uuid>)>,
}

#[async_trait::async_trait]
impl AuthRepository for StubAuthRepo {
    async fn resolve_membership(
        &self,
        user_id: &str,
        _session_id: Option<&str>,
        requested_org_id: Option<Uuid>,
        jwt_active_org_id: Option<Uuid>,
    ) -> Result<(Uuid, Role, Vec<Uuid>), ApiError> {
        let org_id = requested_org_id
            .or(jwt_active_org_id)
            .ok_or_else(|| ApiError::Forbidden("No organization context".to_string()))?;

        match self.memberships.get(&(user_id.to_string(), org_id)) {
            Some((role, warehouses)) => Ok((org_id, *role, warehouses.clone())),
            None => Err(ApiError::Forbidden(
                "User is not a member of the requested organization".to_string(),
            )),
        }
    }
}

#[derive(Serialize)]
struct TestClaims {
    sub: String,
    email: String,
    sid: String,
    active_organization_id: String,
    exp: usize,
    iss: String,
    aud: String,
}

fn sign_hs_or_hmac_fixture() -> (String, JwkSet, String) {
    // Use an ephemeral HMAC-based JWK? Wait: jsonwebtoken JwkSet supports `oct` or `RSA`.
    // For `jsonwebtoken` `DecodingKey::from_jwk`, `oct` (HS256) works cleanly without needing external PEM fixtures!
    let secret = b"test-signing-key-32-bytes-minimum!!";
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let k = b64.encode(secret);
    let jwk_json = serde_json::json!({
        "keys": [{
            "kty": "oct",
            "kid": "test-kid-1",
            "alg": "HS256",
            "k": k
        }]
    });
    let jwks: JwkSet = serde_json::from_value(jwk_json).unwrap();
    ("test-kid-1".to_string(), jwks, String::from_utf8_lossy(secret).to_string())
}

async fn make_test_app(
    memberships: HashMap<(String, Uuid), (Role, Vec<Uuid>)>,
) -> (axum::Router, String, String) {
    let config = Arc::new(AppConfig::from_env().unwrap());
    let pool = PgPoolOptions::new()
        .connect_lazy(&config.database_url)
        .unwrap();
    let jwks_verifier = JwksVerifier::new(
        config.better_auth_jwks_url.clone(),
        config.better_auth_issuer.clone(),
        config.better_auth_audience.clone(),
    );
    let (kid, jwks, secret) = sign_hs_or_hmac_fixture();
    jwks_verifier.seed_static_jwks(jwks).await;

    let state = AppState {
        config,
        pool,
        jwks: jwks_verifier,
        auth_repo: Arc::new(StubAuthRepo { memberships }),
        metrics: Arc::new(AppMetrics::default()),
        http_client: reqwest::Client::new(),
    };
    let (app, _) = build_openapi_and_router(state);
    (app, kid, secret)
}

fn mint_jwt(kid: &str, secret: &str, user_id: &str, org_id: Uuid, exp_offset_sec: i64) -> String {
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some(kid.to_string());
    let claims = TestClaims {
        sub: user_id.to_string(),
        email: format!("{user_id}@stockmind.local"),
        sid: "sess_1".to_string(),
        active_organization_id: org_id.to_string(),
        exp: (chrono::Utc::now().timestamp() + exp_offset_sec) as usize,
        iss: "http://localhost:8787".to_string(),
        aud: "stockmind-api".to_string(),
    };
    jsonwebtoken::encode(&header, &claims, &EncodingKey::from_secret(secret.as_bytes())).unwrap()
}

#[tokio::test]
async fn health_and_openapi_contract_parity() {
    let (app, _, _) = make_test_app(HashMap::new()).await;

    let health_res = app
        .clone()
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(health_res.status(), StatusCode::OK);
    assert!(health_res.headers().contains_key("x-request-id"));

    let spec_res = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(spec_res.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(spec_res.into_body(), usize::MAX)
        .await
        .unwrap();
    let live_spec: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let live_paths = live_spec["paths"].as_object().unwrap();

    // Load published contracts/openapi.json and verify every Rust API path is documented in the contract
    let contract_raw = std::fs::read_to_string("../../contracts/openapi.json").unwrap();
    let contract_spec: serde_json::Value = serde_json::from_str(&contract_raw).unwrap();
    let contract_paths = contract_spec["paths"].as_object().unwrap();

    for path in live_paths.keys() {
        assert!(
            contract_paths.contains_key(path),
            "Live Rust route '{path}' is missing from contracts/openapi.json"
        );
    }
}

#[tokio::test]
async fn enforces_rfc9457_errors_jwt_expiry_cross_org_isolation_and_rbac() {
    let org_a = Uuid::new_v4();
    let org_b = Uuid::new_v4();
    let wh_allowed = Uuid::new_v4();
    let wh_forbidden = Uuid::new_v4();

    let mut memberships = HashMap::new();
    memberships.insert(
        ("usr_worker".to_string(), org_a),
        (Role::Worker, vec![wh_allowed]),
    );

    let (app, kid, secret) = make_test_app(memberships).await;

    // 1. Unauthenticated request returns 401 RFC 9457 Problem Details
    let unauth = app
        .clone()
        .oneshot(Request::builder().uri("/api/v1/me").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        unauth.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/problem+json"
    );

    // 2. Expired JWT is rejected
    let expired_tok = mint_jwt(&kid, &secret, "usr_worker", org_a, -120);
    let exp_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/me")
                .header(header::AUTHORIZATION, format!("Bearer {expired_tok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(exp_res.status(), StatusCode::UNAUTHORIZED);

    // 3. Valid JWT returns authoritative server-side role (ignores spoofed headers)
    let valid_tok = mint_jwt(&kid, &secret, "usr_worker", org_a, 600);
    let me_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/me")
                .header(header::AUTHORIZATION, format!("Bearer {valid_tok}"))
                .header("X-Role", "owner") // Attempted spoofing
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(me_res.status(), StatusCode::OK);
    let me_bytes = axum::body::to_bytes(me_res.into_body(), usize::MAX).await.unwrap();
    let me_json: serde_json::Value = serde_json::from_slice(&me_bytes).unwrap();
    assert_eq!(me_json["role"], "worker");

    // 4. Cross-organization access attempt is denied with 403 Forbidden
    let cross_org_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/me")
                .header(header::AUTHORIZATION, format!("Bearer {valid_tok}"))
                .header("X-Organization-Id", org_b.to_string())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_org_res.status(), StatusCode::FORBIDDEN);

    // 5. Worker lacks WarehouseWrite permission -> 403 Forbidden
    let create_wh_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/warehouses")
                .header(header::AUTHORIZATION, format!("Bearer {valid_tok}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"code":"WH-X","name":"Rogue","width_m":20,"height_m":8,"depth_m":20}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_wh_res.status(), StatusCode::FORBIDDEN);

    // 6. Worker cannot access an unassigned warehouse -> 403 Forbidden
    let unallowed_wh_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/warehouses/{wh_forbidden}/routes/plan"))
                .header(header::AUTHORIZATION, format!("Bearer {valid_tok}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"algorithm":"a_star","start":{"x":1,"y":0,"z":1},"destination_location_id":"01950f40-4000-7000-8000-000000000001"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unallowed_wh_res.status(), StatusCode::FORBIDDEN);

    // 7. Internal scheduled automation rejects forged HMAC signature
    let bad_hmac_res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/internal/automation/expiry-check")
                .header("X-Internal-Signature", "deadbeef")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"execution_key":"cron:test:1"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_hmac_res.status(), StatusCode::UNAUTHORIZED);
}
