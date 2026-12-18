use crate::auth::{
    begin_tenant_tx, require_permission, require_warehouse_access, verify_internal_hmac, AppState,
    AuthUser,
};
use crate::outbox::enqueue_outbox_event;
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, NaiveDate, Utc};
use inventory::{prioritize_fefo, FefoBatchInput, FefoRecommendation};
use serde::{Deserialize, Serialize};
use shared::{
    ApiError, EventCategory, EventEnvelope, PaginatedResponse, PaginationParams, Permission,
    Point3D,
};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Alert {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub warehouse_id: Uuid,
    pub product_id: Option<Uuid>,
    pub batch_id: Option<Uuid>,
    pub alert_type: String,
    pub severity: String,
    pub status: String,
    pub message: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct AlertFilterQuery {
    pub status: Option<String>,
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct FefoQuery {
    pub product_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ScheduledExpiryCheckRequest {
    pub execution_key: String,
    pub warehouse_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ScheduledExpiryCheckResponse {
    pub execution_key: String,
    pub deduplicated: bool,
    pub alerts_created: i64,
    pub warehouses_scanned: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RetrievalTaskItemDto {
    pub product_id: Uuid,
    pub batch_id: Uuid,
    pub location_id: Option<Uuid>,
    pub quantity: i32,
    pub picked_quantity: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RetrievalTask {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub warehouse_id: Uuid,
    pub assigned_to_user_id: Option<String>,
    pub status: String,
    pub priority: String,
    pub items: Vec<RetrievalTaskItemDto>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct TaskFilterQuery {
    pub status: Option<String>,
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTaskItemInput {
    pub batch_id: Uuid,
    pub quantity: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTaskRequest {
    pub assigned_to_user_id: Option<String>,
    #[serde(default = "default_priority")]
    pub priority: String,
    pub items: Vec<CreateTaskItemInput>,
}

fn default_priority() -> String {
    "normal".to_string()
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTaskProgressItem {
    pub batch_id: Uuid,
    pub picked_quantity: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTaskProgressRequest {
    pub picked_items: Vec<UpdateTaskProgressItem>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReviewTaskRequest {
    pub approved: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReportWorkerPositionRequest {
    pub floor: i32,
    pub position: Point3D,
    pub heading_deg: Option<f64>,
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/alerts",
    tag = "Expiry & Alerts",
    security(("bearerAuth" = [])),
    params(AlertFilterQuery),
    responses((status = 200, body = PaginatedResponse<Alert>))
)]
pub async fn list_alerts(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Query(filter): Query<AlertFilterQuery>,
) -> Result<Json<PaginatedResponse<Alert>>, ApiError> {
    require_permission(&ctx, Permission::AlertRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    let (page, per_page, limit, offset) = filter.pagination.normalized();

    let total: (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*)::bigint
        FROM alerts
        WHERE organization_id = $1 AND warehouse_id = $2
          AND ($3::text IS NULL OR status = $3)
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(&filter.status)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let rows: Vec<(
        Uuid,
        Uuid,
        Uuid,
        Option<Uuid>,
        Option<Uuid>,
        String,
        String,
        String,
        String,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        SELECT id, organization_id, warehouse_id, product_id, batch_id, alert_type, severity, status, message, created_at
        FROM alerts
        WHERE organization_id = $1 AND warehouse_id = $2
          AND ($3::text IS NULL OR status = $3)
        ORDER BY created_at DESC
        LIMIT $4 OFFSET $5
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(&filter.status)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let items = rows
        .into_iter()
        .map(|r| Alert {
            id: r.0,
            organization_id: r.1,
            warehouse_id: r.2,
            product_id: r.3,
            batch_id: r.4,
            alert_type: r.5,
            severity: r.6,
            status: r.7,
            message: r.8,
            created_at: r.9,
        })
        .collect();

    Ok(Json(PaginatedResponse::new(items, page, per_page, total.0)))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/alerts/{alert_id}/acknowledge",
    tag = "Expiry & Alerts",
    security(("bearerAuth" = [])),
    responses((status = 200, body = Alert))
)]
pub async fn acknowledge_alert(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, alert_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Alert>, ApiError> {
    require_permission(&ctx, Permission::AlertManage)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let row: Option<(
        Uuid,
        Uuid,
        Uuid,
        Option<Uuid>,
        Option<Uuid>,
        String,
        String,
        String,
        String,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        UPDATE alerts
        SET status = 'acknowledged', acknowledged_by = $1, updated_at = NOW()
        WHERE id = $2 AND warehouse_id = $3 AND organization_id = $4 AND status = 'open'
        RETURNING id, organization_id, warehouse_id, product_id, batch_id, alert_type, severity, status, message, created_at
        "#,
    )
    .bind(&ctx.user_id)
    .bind(alert_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let r = row.ok_or_else(|| {
        ApiError::Conflict("Alert not found or is not in 'open' status".to_string())
    })?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(Alert {
        id: r.0,
        organization_id: r.1,
        warehouse_id: r.2,
        product_id: r.3,
        batch_id: r.4,
        alert_type: r.5,
        severity: r.6,
        status: r.7,
        message: r.8,
        created_at: r.9,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/alerts/{alert_id}/resolve",
    tag = "Expiry & Alerts",
    security(("bearerAuth" = [])),
    responses((status = 200, body = Alert))
)]
pub async fn resolve_alert(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, alert_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Alert>, ApiError> {
    require_permission(&ctx, Permission::AlertManage)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let row: Option<(
        Uuid,
        Uuid,
        Uuid,
        Option<Uuid>,
        Option<Uuid>,
        String,
        String,
        String,
        String,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        UPDATE alerts
        SET status = 'resolved', resolved_by = $1, updated_at = NOW()
        WHERE id = $2 AND warehouse_id = $3 AND organization_id = $4 AND status IN ('open', 'acknowledged')
        RETURNING id, organization_id, warehouse_id, product_id, batch_id, alert_type, severity, status, message, created_at
        "#,
    )
    .bind(&ctx.user_id)
    .bind(alert_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let r = row.ok_or_else(|| {
        ApiError::Conflict("Alert not found or already resolved".to_string())
    })?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(Alert {
        id: r.0,
        organization_id: r.1,
        warehouse_id: r.2,
        product_id: r.3,
        batch_id: r.4,
        alert_type: r.5,
        severity: r.6,
        status: r.7,
        message: r.8,
        created_at: r.9,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/fefo-recommendations",
    tag = "Expiry & Alerts",
    security(("bearerAuth" = [])),
    params(FefoQuery),
    responses((status = 200, body = Vec<FefoRecommendation>))
)]
pub async fn fefo_recommendations(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Query(query): Query<FefoQuery>,
) -> Result<Json<Vec<FefoRecommendation>>, ApiError> {
    require_permission(&ctx, Permission::InventoryRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let rows: Vec<(Uuid, Uuid, String, String, Option<Uuid>, Option<NaiveDate>, i32)> =
        sqlx::query_as(
            r#"
            SELECT b.id, b.product_id, p.sku, b.batch_number, b.location_id, b.expiry_date, b.available_qty
            FROM inventory_batches b
            JOIN products p ON p.id = b.product_id
            WHERE b.organization_id = $1 AND b.warehouse_id = $2
              AND b.available_qty > 0
              AND ($3::uuid IS NULL OR b.product_id = $3)
            "#,
        )
        .bind(ctx.organization_id)
        .bind(warehouse_id)
        .bind(query.product_id)
        .fetch_all(&state.pool)
        .await
        .map_err(anyhow::Error::from)?;

    let inputs = rows
        .into_iter()
        .map(|r| FefoBatchInput {
            batch_id: r.0,
            product_id: r.1,
            sku: r.2,
            batch_number: r.3,
            location_id: r.4,
            expiry_date: r.5,
            available_qty: r.6,
        })
        .collect();

    Ok(Json(prioritize_fefo(inputs, Utc::now().date_naive())))
}

#[utoipa::path(
    post,
    path = "/api/v1/internal/automation/expiry-check",
    tag = "Expiry & Alerts",
    security(("internalHmac" = [])),
    request_body = ScheduledExpiryCheckRequest,
    responses((status = 200, body = ScheduledExpiryCheckResponse))
)]
pub async fn scheduled_expiry_check(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<ScheduledExpiryCheckResponse>, ApiError> {
    let sig = headers
        .get("X-Internal-Signature")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::Unauthorized("Missing X-Internal-Signature".to_string()))?;

    if !verify_internal_hmac(&state.config.internal_service_secret, sig, &body) {
        return Err(ApiError::Unauthorized(
            "Invalid internal HMAC signature".to_string(),
        ));
    }

    let req: ScheduledExpiryCheckRequest = serde_json::from_slice(&body)
        .map_err(|e| ApiError::Validation(format!("Invalid JSON payload: {e}")))?;

    let mut tx = state.pool.begin().await.map_err(anyhow::Error::from)?;
    let inserted = sqlx::query(
        r#"
        INSERT INTO scheduled_executions (execution_key, job_name, status)
        VALUES ($1, 'expiry_and_low_stock_check', 'running')
        ON CONFLICT (execution_key) DO NOTHING
        "#,
    )
    .bind(&req.execution_key)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    if inserted.rows_affected() == 0 {
        tx.commit().await.map_err(anyhow::Error::from)?;
        return Ok(Json(ScheduledExpiryCheckResponse {
            execution_key: req.execution_key,
            deduplicated: true,
            alerts_created: 0,
            warehouses_scanned: 0,
        }));
    }

    let today = Utc::now().date_naive();
    let batch_rows: Vec<(
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
        Option<NaiveDate>,
        i32,
        i32,
    )> = sqlx::query_as(
        r#"
        SELECT b.id, b.organization_id, b.warehouse_id, b.product_id, p.sku, b.batch_number,
               b.expiry_date, b.available_qty, p.expiry_warning_days
        FROM inventory_batches b
        JOIN products p ON p.id = b.product_id
        WHERE ($1::uuid IS NULL OR b.warehouse_id = $1)
          AND b.available_qty > 0
          AND b.expiry_date IS NOT NULL
          AND b.expiry_date <= (CURRENT_DATE + p.expiry_warning_days)
        "#,
    )
    .bind(req.warehouse_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let mut alerts_created = 0i64;
    let mut warehouses_seen = std::collections::HashSet::new();

    for (batch_id, org_id, wh_id, prod_id, sku, batch_num, exp_opt, _avail, _warn_days) in batch_rows
    {
        warehouses_seen.insert(wh_id);
        let Some(exp_date) = exp_opt else { continue };
        let days_remaining = (exp_date - today).num_days();
        let (alert_type, severity, msg) = if days_remaining < 0 {
            (
                "expired_batch",
                "critical",
                format!("Batch {batch_num} of SKU {sku} expired on {exp_date}"),
            )
        } else {
            (
                "upcoming_expiry",
                if days_remaining <= 3 { "critical" } else { "warning" },
                format!("Batch {batch_num} of SKU {sku} expires in {days_remaining} day(s) ({exp_date})"),
            )
        };

        let dedup_key = format!("{alert_type}:{batch_id}:{exp_date}");
        let alert_id = Uuid::now_v7();
        let ins = sqlx::query(
            r#"
            INSERT INTO alerts (id, organization_id, warehouse_id, product_id, batch_id, alert_type, severity, status, dedup_key, message)
            VALUES ($1,$2,$3,$4,$5,$6,$7,'open',$8,$9)
            ON CONFLICT (warehouse_id, dedup_key) DO NOTHING
            "#,
        )
        .bind(alert_id)
        .bind(org_id)
        .bind(wh_id)
        .bind(prod_id)
        .bind(batch_id)
        .bind(alert_type)
        .bind(severity)
        .bind(&dedup_key)
        .bind(&msg)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        if ins.rows_affected() > 0 {
            alerts_created += 1;
            let env = EventEnvelope::new(
                EventCategory::ExpiryDetected,
                org_id,
                wh_id,
                None,
                serde_json::json!({
                    "alert_id": alert_id,
                    "severity": severity,
                    "alert_type": alert_type,
                    "batch_id": batch_id,
                    "product_id": prod_id,
                    "sku": sku,
                    "expiry_date": exp_date,
                    "days_remaining": days_remaining
                }),
            );
            enqueue_outbox_event(&mut tx, &env)
                .await
                .map_err(anyhow::Error::from)?;
        }
    }

    // Low-stock scan
    let low_rows: Vec<(Uuid, Uuid, Uuid, String, i64, i32)> = sqlx::query_as(
        r#"
        SELECT b.organization_id, b.warehouse_id, p.id, p.sku, SUM(b.available_qty)::bigint, p.low_stock_threshold
        FROM products p
        JOIN inventory_batches b ON b.product_id = p.id
        WHERE ($1::uuid IS NULL OR b.warehouse_id = $1)
        GROUP BY b.organization_id, b.warehouse_id, p.id, p.sku, p.low_stock_threshold
        HAVING SUM(b.available_qty) <= p.low_stock_threshold
        "#,
    )
    .bind(req.warehouse_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    for (org_id, wh_id, prod_id, sku, qty, thresh) in low_rows {
        warehouses_seen.insert(wh_id);
        let dedup_key = format!("low_stock:{prod_id}:{today}");
        let alert_id = Uuid::now_v7();
        let ins = sqlx::query(
            r#"
            INSERT INTO alerts (id, organization_id, warehouse_id, product_id, alert_type, severity, status, dedup_key, message)
            VALUES ($1,$2,$3,$4,'low_stock','warning','open',$5,$6)
            ON CONFLICT (warehouse_id, dedup_key) DO NOTHING
            "#,
        )
        .bind(alert_id)
        .bind(org_id)
        .bind(wh_id)
        .bind(prod_id)
        .bind(&dedup_key)
        .bind(format!("SKU {sku} available stock ({qty}) is at/below threshold ({thresh})"))
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        if ins.rows_affected() > 0 {
            alerts_created += 1;
        }
    }

    sqlx::query(
        r#"UPDATE scheduled_executions SET status = 'completed', alerts_created = $1 WHERE execution_key = $2"#,
    )
    .bind(alerts_created as i32)
    .bind(&req.execution_key)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(ScheduledExpiryCheckResponse {
        execution_key: req.execution_key,
        deduplicated: false,
        alerts_created,
        warehouses_scanned: warehouses_seen.len() as i64,
    }))
}

async fn load_task_full(
    pool: &sqlx::PgPool,
    org_id: Uuid,
    warehouse_id: Uuid,
    task_id: Uuid,
) -> Result<RetrievalTask, ApiError> {
    let row: Option<(Uuid, Uuid, Uuid, Option<String>, String, String, DateTime<Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, organization_id, warehouse_id, assigned_to_user_id, status, priority, created_at
            FROM retrieval_tasks
            WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3
            "#,
        )
        .bind(task_id)
        .bind(warehouse_id)
        .bind(org_id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)?;

    let (id, organization_id, warehouse_id, assigned_to_user_id, status, priority, created_at) =
        row.ok_or_else(|| ApiError::NotFound("Retrieval task not found".to_string()))?;

    let item_rows: Vec<(Uuid, Uuid, Option<Uuid>, i32, i32)> = sqlx::query_as(
        r#"SELECT product_id, batch_id, location_id, quantity, picked_quantity FROM retrieval_task_items WHERE task_id = $1"#,
    )
    .bind(task_id)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let items = item_rows
        .into_iter()
        .map(|r| RetrievalTaskItemDto {
            product_id: r.0,
            batch_id: r.1,
            location_id: r.2,
            quantity: r.3,
            picked_quantity: r.4,
        })
        .collect();

    Ok(RetrievalTask {
        id,
        organization_id,
        warehouse_id,
        assigned_to_user_id,
        status,
        priority,
        items,
        created_at,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/tasks",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    params(TaskFilterQuery),
    responses((status = 200, body = PaginatedResponse<RetrievalTask>))
)]
pub async fn list_tasks(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Query(filter): Query<TaskFilterQuery>,
) -> Result<Json<PaginatedResponse<RetrievalTask>>, ApiError> {
    require_permission(&ctx, Permission::TaskRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    let (page, per_page, limit, offset) = filter.pagination.normalized();

    let total: (i64,) = sqlx::query_as(
        r#"SELECT COUNT(*)::bigint FROM retrieval_tasks WHERE organization_id = $1 AND warehouse_id = $2 AND ($3::text IS NULL OR status = $3)"#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(&filter.status)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let ids: Vec<(Uuid,)> = sqlx::query_as(
        r#"
        SELECT id FROM retrieval_tasks
        WHERE organization_id = $1 AND warehouse_id = $2
          AND ($3::text IS NULL OR status = $3)
        ORDER BY created_at DESC
        LIMIT $4 OFFSET $5
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(&filter.status)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let mut tasks = Vec::with_capacity(ids.len());
    for (tid,) in ids {
        tasks.push(load_task_full(&state.pool, ctx.organization_id, warehouse_id, tid).await?);
    }

    Ok(Json(PaginatedResponse::new(tasks, page, per_page, total.0)))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/tasks",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    request_body = CreateTaskRequest,
    responses((status = 201, body = RetrievalTask))
)]
pub async fn create_task(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<CreateTaskRequest>,
) -> Result<(StatusCode, Json<RetrievalTask>), ApiError> {
    require_permission(&ctx, Permission::TaskAssign)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    if req.items.is_empty() {
        return Err(ApiError::Validation("Task must include at least one item".to_string()));
    }

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let task_id = Uuid::now_v7();
    let status = if req.assigned_to_user_id.is_some() {
        "assigned"
    } else {
        "pending"
    };

    sqlx::query(
        r#"
        INSERT INTO retrieval_tasks (id, organization_id, warehouse_id, assigned_to_user_id, created_by_user_id, status, priority)
        VALUES ($1,$2,$3,$4,$5,$6,$7)
        "#,
    )
    .bind(task_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(&req.assigned_to_user_id)
    .bind(&ctx.user_id)
    .bind(status)
    .bind(&req.priority)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    for item in &req.items {
        if item.quantity <= 0 {
            return Err(ApiError::Validation("Item quantity must be positive".to_string()));
        }
        let batch_row: Option<(Uuid, Option<Uuid>, i32)> = sqlx::query_as(
            r#"SELECT product_id, location_id, available_qty FROM inventory_batches WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3 FOR UPDATE"#,
        )
        .bind(item.batch_id)
        .bind(warehouse_id)
        .bind(ctx.organization_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        let (product_id, location_id, avail) = batch_row
            .ok_or_else(|| ApiError::NotFound(format!("Batch {} not found", item.batch_id)))?;
        if avail < item.quantity {
            return Err(ApiError::Conflict(format!(
                "Insufficient stock in batch {}: available {avail}, requested {}",
                item.batch_id, item.quantity
            )));
        }

        sqlx::query(
            r#"UPDATE inventory_batches SET available_qty = available_qty - $1, reserved_qty = reserved_qty + $1, updated_at = NOW() WHERE id = $2"#,
        )
        .bind(item.quantity)
        .bind(item.batch_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        let res_id = Uuid::now_v7();
        sqlx::query(
            r#"INSERT INTO stock_reservations (id, organization_id, warehouse_id, batch_id, task_id, quantity, status, created_by) VALUES ($1,$2,$3,$4,$5,$6,'active',$7)"#,
        )
        .bind(res_id)
        .bind(ctx.organization_id)
        .bind(warehouse_id)
        .bind(item.batch_id)
        .bind(task_id)
        .bind(item.quantity)
        .bind(&ctx.user_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        sqlx::query(
            r#"INSERT INTO retrieval_task_items (id, task_id, product_id, batch_id, location_id, reservation_id, quantity) VALUES ($1,$2,$3,$4,$5,$6,$7)"#,
        )
        .bind(Uuid::now_v7())
        .bind(task_id)
        .bind(product_id)
        .bind(item.batch_id)
        .bind(location_id)
        .bind(res_id)
        .bind(item.quantity)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    let env = EventEnvelope::new(
        EventCategory::TaskAssigned,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "task_id": task_id,
            "status": status,
            "assigned_to_user_id": req.assigned_to_user_id,
            "priority": req.priority,
            "item_count": req.items.len()
        }),
    );
    enqueue_outbox_event(&mut tx, &env)
        .await
        .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    let task = load_task_full(&state.pool, ctx.organization_id, warehouse_id, task_id).await?;
    Ok((StatusCode::CREATED, Json(task)))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/tasks/{task_id}/accept",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    responses((status = 200, body = RetrievalTask))
)]
pub async fn accept_task(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, task_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<RetrievalTask>, ApiError> {
    require_permission(&ctx, Permission::TaskExecute)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    // Atomic exclusive claim: succeeds only if task is pending, or assigned specifically to this user
    let claimed: Option<(Uuid,)> = sqlx::query_as(
        r#"
        UPDATE retrieval_tasks
        SET status = 'accepted', assigned_to_user_id = $1, updated_at = NOW()
        WHERE id = $2 AND warehouse_id = $3 AND organization_id = $4
          AND (
              status = 'pending'
              OR (status = 'assigned' AND (assigned_to_user_id IS NULL OR assigned_to_user_id = $1))
          )
        RETURNING id
        "#,
    )
    .bind(&ctx.user_id)
    .bind(task_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    if claimed.is_none() {
        return Err(ApiError::Conflict(
            "Retrieval task has already been claimed by another worker or cannot be accepted".to_string(),
        ));
    }

    let env = EventEnvelope::new(
        EventCategory::TaskAccepted,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "task_id": task_id,
            "worker_user_id": ctx.user_id
        }),
    );
    enqueue_outbox_event(&mut tx, &env)
        .await
        .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(
        load_task_full(&state.pool, ctx.organization_id, warehouse_id, task_id).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/tasks/{task_id}/progress",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    request_body = UpdateTaskProgressRequest,
    responses((status = 200, body = RetrievalTask))
)]
pub async fn update_task_progress(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, task_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateTaskProgressRequest>,
) -> Result<Json<RetrievalTask>, ApiError> {
    require_permission(&ctx, Permission::TaskExecute)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let updated: Option<(Uuid,)> = sqlx::query_as(
        r#"
        UPDATE retrieval_tasks
        SET status = 'in_progress', updated_at = NOW()
        WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3
          AND assigned_to_user_id = $4 AND status IN ('accepted', 'in_progress')
        RETURNING id
        "#,
    )
    .bind(task_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .bind(&ctx.user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    if updated.is_none() {
        return Err(ApiError::Conflict(
            "Task is not assigned to caller or not in an executable state".to_string(),
        ));
    }

    for item in req.picked_items {
        sqlx::query(
            r#"UPDATE retrieval_task_items SET picked_quantity = LEAST(quantity, $1) WHERE task_id = $2 AND batch_id = $3"#,
        )
        .bind(item.picked_quantity)
        .bind(task_id)
        .bind(item.batch_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(Json(
        load_task_full(&state.pool, ctx.organization_id, warehouse_id, task_id).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/tasks/{task_id}/complete",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    responses((status = 200, body = RetrievalTask))
)]
pub async fn complete_task(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, task_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<RetrievalTask>, ApiError> {
    require_permission(&ctx, Permission::TaskExecute)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let task_row: Option<(Option<String>, String)> = sqlx::query_as(
        r#"SELECT assigned_to_user_id, status FROM retrieval_tasks WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3 FOR UPDATE"#,
    )
    .bind(task_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let (assignee, status) =
        task_row.ok_or_else(|| ApiError::NotFound("Task not found".to_string()))?;
    if !matches!(status.as_str(), "accepted" | "in_progress") {
        return Err(ApiError::Conflict(format!("Task in status '{status}' cannot be completed")));
    }
    if assignee.as_deref() != Some(ctx.user_id.as_str()) && !ctx.has_permission(Permission::TaskReview) {
        return Err(ApiError::Forbidden("Only assigned worker or supervisor can complete task".to_string()));
    }

    let items: Vec<(Uuid, Option<Uuid>, i32)> = sqlx::query_as(
        r#"SELECT batch_id, reservation_id, quantity FROM retrieval_task_items WHERE task_id = $1"#,
    )
    .bind(task_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    for (batch_id, res_id, qty) in items {
        sqlx::query(
            r#"UPDATE inventory_batches SET reserved_qty = GREATEST(0, reserved_qty - $1), updated_at = NOW() WHERE id = $2"#,
        )
        .bind(qty)
        .bind(batch_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        if let Some(rid) = res_id {
            sqlx::query(r#"UPDATE stock_reservations SET status = 'consumed', updated_at = NOW() WHERE id = $1"#)
                .bind(rid)
                .execute(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
        }

        sqlx::query(
            r#"INSERT INTO stock_movements (id, organization_id, warehouse_id, batch_id, movement_type, quantity_delta, reason, actor_user_id) VALUES ($1,$2,$3,$4,'pick',$5,'Retrieval task completed',$6)"#,
        )
        .bind(Uuid::now_v7())
        .bind(ctx.organization_id)
        .bind(warehouse_id)
        .bind(batch_id)
        .bind(-qty)
        .bind(&ctx.user_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    sqlx::query(
        r#"UPDATE retrieval_task_items SET picked_quantity = quantity WHERE task_id = $1"#,
    )
    .bind(task_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    sqlx::query(
        r#"UPDATE retrieval_tasks SET status = 'completed', updated_at = NOW() WHERE id = $1"#,
    )
    .bind(task_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let env = EventEnvelope::new(
        EventCategory::TaskCompleted,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({ "task_id": task_id, "completed_by": ctx.user_id }),
    );
    enqueue_outbox_event(&mut tx, &env)
        .await
        .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(
        load_task_full(&state.pool, ctx.organization_id, warehouse_id, task_id).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/tasks/{task_id}/cancel",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    responses((status = 200, body = RetrievalTask))
)]
pub async fn cancel_task(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, task_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<RetrievalTask>, ApiError> {
    require_permission(&ctx, Permission::TaskAssign)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let row: Option<(String,)> = sqlx::query_as(
        r#"SELECT status FROM retrieval_tasks WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3 FOR UPDATE"#,
    )
    .bind(task_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    let (status,) = row.ok_or_else(|| ApiError::NotFound("Task not found".to_string()))?;
    if matches!(status.as_str(), "completed" | "reviewed" | "cancelled") {
        return Err(ApiError::Conflict(format!("Task in status '{status}' cannot be cancelled")));
    }

    let items: Vec<(Uuid, Option<Uuid>, i32)> = sqlx::query_as(
        r#"SELECT batch_id, reservation_id, quantity FROM retrieval_task_items WHERE task_id = $1"#,
    )
    .bind(task_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    for (batch_id, res_id, qty) in items {
        if let Some(rid) = res_id {
            let released = sqlx::query(
                r#"UPDATE stock_reservations SET status = 'released', updated_at = NOW() WHERE id = $1 AND status = 'active'"#,
            )
            .bind(rid)
            .execute(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;

            if released.rows_affected() > 0 {
                sqlx::query(
                    r#"UPDATE inventory_batches SET available_qty = available_qty + $1, reserved_qty = GREATEST(0, reserved_qty - $1), updated_at = NOW() WHERE id = $2"#,
                )
                .bind(qty)
                .bind(batch_id)
                .execute(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
            }
        }
    }

    sqlx::query(r#"UPDATE retrieval_tasks SET status = 'cancelled', updated_at = NOW() WHERE id = $1"#)
        .bind(task_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(Json(
        load_task_full(&state.pool, ctx.organization_id, warehouse_id, task_id).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/tasks/{task_id}/review",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    request_body = ReviewTaskRequest,
    responses((status = 200, body = RetrievalTask))
)]
pub async fn review_task(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, task_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<ReviewTaskRequest>,
) -> Result<Json<RetrievalTask>, ApiError> {
    require_permission(&ctx, Permission::TaskReview)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let updated = sqlx::query(
        r#"
        UPDATE retrieval_tasks
        SET status = 'reviewed', reviewed_by_user_id = $1, review_approved = $2, review_notes = $3, updated_at = NOW()
        WHERE id = $4 AND warehouse_id = $5 AND organization_id = $6 AND status = 'completed'
        "#,
    )
    .bind(&ctx.user_id)
    .bind(req.approved)
    .bind(&req.notes)
    .bind(task_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    if updated.rows_affected() == 0 {
        return Err(ApiError::Conflict(
            "Task not found or not yet in 'completed' status".to_string(),
        ));
    }
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(
        load_task_full(&state.pool, ctx.organization_id, warehouse_id, task_id).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/workers/position",
    tag = "Retrieval Tasks",
    security(("bearerAuth" = [])),
    request_body = ReportWorkerPositionRequest,
    responses((status = 202))
)]
pub async fn report_worker_position(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<ReportWorkerPositionRequest>,
) -> Result<StatusCode, ApiError> {
    require_permission(&ctx, Permission::TaskExecute)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    if !req.position.x.is_finite() || !req.position.y.is_finite() || !req.position.z.is_finite() {
        return Err(ApiError::Validation("Invalid worker coordinates".to_string()));
    }

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let env = EventEnvelope::new(
        EventCategory::WorkerPositionUpdated,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "user_id": ctx.user_id,
            "floor": req.floor,
            "position": req.position,
            "heading_deg": req.heading_deg,
            "source": "client_reported"
        }),
    );
    enqueue_outbox_event(&mut tx, &env)
        .await
        .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(StatusCode::ACCEPTED)
}
