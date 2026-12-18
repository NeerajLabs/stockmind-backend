use crate::auth::{require_permission, AppState, AuthUser};
use crate::metrics::MetricsSnapshot;
use axum::{extract::State, http::StatusCode, Json};
use chrono::{DateTime, Utc};
use serde::Serialize;
use shared::{ApiError, Permission};
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReadinessResponse {
    pub status: String,
    pub database: String,
    pub timestamp: DateTime<Utc>,
}

#[utoipa::path(
    get,
    path = "/health",
    tag = "System",
    responses((status = 200, body = HealthResponse))
)]
pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_string(),
        service: "stockmind-rust-api".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        timestamp: Utc::now(),
    })
}

#[utoipa::path(
    get,
    path = "/ready",
    tag = "System",
    responses(
        (status = 200, body = ReadinessResponse),
        (status = 503, body = shared::ProblemDetails)
    )
)]
pub async fn ready(State(state): State<AppState>) -> Result<(StatusCode, Json<ReadinessResponse>), ApiError> {
    let ok = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.pool)
        .await
        .is_ok();

    if ok {
        Ok((
            StatusCode::OK,
            Json(ReadinessResponse {
                status: "ready".to_string(),
                database: "connected".to_string(),
                timestamp: Utc::now(),
            }),
        ))
    } else {
        Err(ApiError::Upstream("PostgreSQL connectivity check failed".to_string()))
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/metrics",
    tag = "System",
    security(("bearerAuth" = [])),
    responses((status = 200, body = MetricsSnapshot))
)]
pub async fn metrics(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
) -> Result<Json<MetricsSnapshot>, ApiError> {
    require_permission(&ctx, Permission::AuditRead)?;
    let (pending, failed): (i64, i64) = sqlx::query_as(
        r#"
        SELECT
            COUNT(*) FILTER (WHERE status = 'pending')::bigint,
            COUNT(*) FILTER (WHERE status = 'failed')::bigint
        FROM event_outbox
        WHERE organization_id = $1
        "#,
    )
    .bind(ctx.organization_id)
    .fetch_one(&state.pool)
    .await
    .unwrap_or((0, 0));

    Ok(Json(state.metrics.snapshot(pending, failed)))
}
