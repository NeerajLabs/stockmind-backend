use crate::auth::{
    begin_tenant_tx, require_permission, require_warehouse_access, sign_realtime_ticket, AppState,
    AuthUser,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use shared::{ApiError, PaginatedResponse, PaginationParams, Permission};
use spatial::Warehouse;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateWarehouseRequest {
    pub code: String,
    pub name: String,
    pub address: Option<String>,
    #[serde(default = "default_tz")]
    pub timezone: String,
    pub width_m: f64,
    pub height_m: f64,
    pub depth_m: f64,
    #[serde(default = "default_floors")]
    pub floors_count: i32,
}

fn default_tz() -> String {
    "UTC".to_string()
}
fn default_floors() -> i32 {
    1
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RealtimeTokenResponse {
    pub ticket: String,
    pub expires_at: DateTime<Utc>,
    pub websocket_url: String,
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses",
    tag = "Warehouses",
    security(("bearerAuth" = [])),
    params(PaginationParams),
    responses((status = 200, body = PaginatedResponse<Warehouse>))
)]
pub async fn list_warehouses(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Query(pagination): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<Warehouse>>, ApiError> {
    require_permission(&ctx, Permission::WarehouseRead)?;
    let (page, per_page, limit, offset) = pagination.normalized();

    let rows: Vec<(
        Uuid,
        Uuid,
        String,
        String,
        Option<String>,
        String,
        f64,
        f64,
        f64,
        i32,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        SELECT id, organization_id, code, name, address, timezone, width_m, height_m, depth_m, floors_count, created_at
        FROM warehouses
        WHERE organization_id = $1
        ORDER BY created_at ASC
        "#,
    )
    .bind(ctx.organization_id)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let filtered: Vec<Warehouse> = rows
        .into_iter()
        .filter(|r| ctx.can_access_warehouse(r.0))
        .map(
            |(id, organization_id, code, name, address, timezone, width_m, height_m, depth_m, floors_count, created_at)| {
                Warehouse {
                    id,
                    organization_id,
                    code,
                    name,
                    address,
                    timezone,
                    width_m,
                    height_m,
                    depth_m,
                    floors_count,
                    created_at,
                }
            },
        )
        .collect();

    let total = filtered.len() as i64;
    let paged = filtered
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();

    Ok(Json(PaginatedResponse::new(paged, page, per_page, total)))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses",
    tag = "Warehouses",
    security(("bearerAuth" = [])),
    request_body = CreateWarehouseRequest,
    responses((status = 201, body = Warehouse))
)]
pub async fn create_warehouse(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Json(req): Json<CreateWarehouseRequest>,
) -> Result<(StatusCode, Json<Warehouse>), ApiError> {
    require_permission(&ctx, Permission::WarehouseWrite)?;
    if req.code.trim().len() < 2
        || req.name.trim().len() < 2
        || req.width_m < 2.0
        || req.height_m < 2.0
        || req.depth_m < 2.0
        || req.floors_count < 1
    {
        return Err(ApiError::Validation(
            "Invalid warehouse code, name, dimensions, or floors_count".to_string(),
        ));
    }

    let id = Uuid::now_v7();
    let now = Utc::now();
    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;

    sqlx::query(
        r#"
        INSERT INTO warehouses (id, organization_id, code, name, address, timezone, width_m, height_m, depth_m, floors_count, created_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
        "#,
    )
    .bind(id)
    .bind(ctx.organization_id)
    .bind(req.code.trim())
    .bind(req.name.trim())
    .bind(&req.address)
    .bind(&req.timezone)
    .bind(req.width_m)
    .bind(req.height_m)
    .bind(req.depth_m)
    .bind(req.floors_count)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(ref db_err) if db_err.code().as_deref() == Some("23505") => {
            ApiError::Conflict(format!("Warehouse code '{}' already exists", req.code))
        }
        other => ApiError::Internal(other.into()),
    })?;

    // Grant creator explicit warehouse access if non-org-wide role
    if !ctx.role.has_org_wide_warehouse_access() {
        sqlx::query(
            r#"
            INSERT INTO warehouse_access (organization_id, warehouse_id, user_id, granted_by)
            VALUES ($1, $2, $3, $3)
            ON CONFLICT (warehouse_id, user_id) DO NOTHING
            "#,
        )
        .bind(ctx.organization_id)
        .bind(id)
        .bind(&ctx.user_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok((
        StatusCode::CREATED,
        Json(Warehouse {
            id,
            organization_id: ctx.organization_id,
            code: req.code.trim().to_string(),
            name: req.name.trim().to_string(),
            address: req.address,
            timezone: req.timezone,
            width_m: req.width_m,
            height_m: req.height_m,
            depth_m: req.depth_m,
            floors_count: req.floors_count,
            created_at: now,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}",
    tag = "Warehouses",
    security(("bearerAuth" = [])),
    responses((status = 200, body = Warehouse))
)]
pub async fn get_warehouse(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> Result<Json<Warehouse>, ApiError> {
    require_permission(&ctx, Permission::WarehouseRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let row: Option<(
        Uuid,
        Uuid,
        String,
        String,
        Option<String>,
        String,
        f64,
        f64,
        f64,
        i32,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        SELECT id, organization_id, code, name, address, timezone, width_m, height_m, depth_m, floors_count, created_at
        FROM warehouses
        WHERE id = $1 AND organization_id = $2
        "#,
    )
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let (id, organization_id, code, name, address, timezone, width_m, height_m, depth_m, floors_count, created_at) =
        row.ok_or_else(|| ApiError::NotFound(format!("Warehouse {warehouse_id} not found")))?;

    Ok(Json(Warehouse {
        id,
        organization_id,
        code,
        name,
        address,
        timezone,
        width_m,
        height_m,
        depth_m,
        floors_count,
        created_at,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/realtime-token",
    tag = "Warehouses",
    security(("bearerAuth" = [])),
    responses((status = 200, body = RealtimeTokenResponse))
)]
pub async fn create_realtime_token(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> Result<Json<RealtimeTokenResponse>, ApiError> {
    require_permission(&ctx, Permission::RealtimeConnect)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    // Ensure warehouse exists inside caller's organization
    let exists: Option<(Uuid,)> = sqlx::query_as(
        r#"SELECT id FROM warehouses WHERE id = $1 AND organization_id = $2"#,
    )
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;
    if exists.is_none() {
        return Err(ApiError::NotFound(format!("Warehouse {warehouse_id} not found")));
    }

    let (ticket, expires_at) = sign_realtime_ticket(&state.config.realtime_ticket_secret, &ctx, warehouse_id)?;
    let ws_base = state
        .config
        .realtime_worker_url
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);

    Ok(Json(RealtimeTokenResponse {
        websocket_url: format!(
            "{}/ws/warehouses/{}?ticket={}",
            ws_base.trim_end_matches('/'),
            warehouse_id,
            ticket
        ),
        ticket,
        expires_at,
    }))
}
