use crate::auth::{begin_tenant_tx, require_permission, AppState, AuthUser};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use shared::{ApiError, PaginatedResponse, PaginationParams, Permission, Role};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Debug, Serialize, ToSchema)]
pub struct AuthContextResponse {
    pub user_id: String,
    pub email: Option<String>,
    pub organization_id: Uuid,
    pub role: Role,
    pub permissions: Vec<Permission>,
    pub allowed_warehouse_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OrganizationMember {
    pub user_id: String,
    pub email: String,
    pub name: String,
    pub role: Role,
    pub warehouse_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetWarehouseAccessRequest {
    pub warehouse_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MemberWarehouseAccessResponse {
    pub user_id: String,
    pub organization_id: Uuid,
    pub warehouse_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AuditLogEntry {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub actor_user_id: String,
    pub operation: String,
    pub entity_type: String,
    pub entity_id: String,
    pub before_value: Option<serde_json::Value>,
    pub after_value: Option<serde_json::Value>,
    pub occurred_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct AuditFilterQuery {
    pub entity_type: Option<String>,
    pub actor_user_id: Option<String>,
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[utoipa::path(
    get,
    path = "/api/v1/me",
    tag = "Auth & Organization",
    security(("bearerAuth" = [])),
    responses((status = 200, body = AuthContextResponse))
)]
pub async fn get_me(AuthUser(ctx): AuthUser) -> Json<AuthContextResponse> {
    let all_perms = [
        Permission::OrganizationManage,
        Permission::OrganizationDelete,
        Permission::MemberManage,
        Permission::WarehouseRead,
        Permission::WarehouseWrite,
        Permission::LayoutRead,
        Permission::LayoutWrite,
        Permission::InventoryRead,
        Permission::InventoryWrite,
        Permission::InventoryTransfer,
        Permission::InventoryImportExport,
        Permission::TaskRead,
        Permission::TaskAssign,
        Permission::TaskExecute,
        Permission::TaskReview,
        Permission::AlertRead,
        Permission::AlertManage,
        Permission::PathfindingRun,
        Permission::OptimizationRun,
        Permission::OptimizationApply,
        Permission::SimulationRun,
        Permission::AiQuery,
        Permission::AiDocumentManage,
        Permission::AuditRead,
        Permission::RealtimeConnect,
    ];
    let permissions = all_perms
        .into_iter()
        .filter(|p| ctx.has_permission(*p))
        .collect();

    Json(AuthContextResponse {
        user_id: ctx.user_id,
        email: ctx.email,
        organization_id: ctx.organization_id,
        role: ctx.role,
        permissions,
        allowed_warehouse_ids: ctx.allowed_warehouse_ids,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/organizations/members",
    tag = "Auth & Organization",
    security(("bearerAuth" = [])),
    params(PaginationParams),
    responses((status = 200, body = PaginatedResponse<OrganizationMember>))
)]
pub async fn list_members(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Query(pagination): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<OrganizationMember>>, ApiError> {
    require_permission(&ctx, Permission::WarehouseRead)?;
    let (page, per_page, limit, offset) = pagination.normalized();

    let total: (i64,) = sqlx::query_as(
        r#"SELECT COUNT(*)::bigint FROM "member" WHERE "organizationId" = $1"#,
    )
    .bind(ctx.organization_id.to_string())
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        r#"
        SELECT u.id, u.email, u.name, m.role
        FROM "member" m
        JOIN "user" u ON u.id = m."userId"
        WHERE m."organizationId" = $1
        ORDER BY m."createdAt" ASC
        LIMIT $2 OFFSET $3
        "#,
    )
    .bind(ctx.organization_id.to_string())
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let mut members = Vec::with_capacity(rows.len());
    for (user_id, email, name, role_str) in rows {
        let wh_rows: Vec<(Uuid,)> = sqlx::query_as(
            r#"SELECT warehouse_id FROM warehouse_access WHERE organization_id = $1 AND user_id = $2"#,
        )
        .bind(ctx.organization_id)
        .bind(&user_id)
        .fetch_all(&state.pool)
        .await
        .map_err(anyhow::Error::from)?;

        members.push(OrganizationMember {
            user_id,
            email,
            name,
            role: Role::parse(&role_str).unwrap_or(Role::Worker),
            warehouse_ids: wh_rows.into_iter().map(|(w,)| w).collect(),
        });
    }

    Ok(Json(PaginatedResponse::new(
        members,
        page,
        per_page,
        total.0,
    )))
}

#[utoipa::path(
    put,
    path = "/api/v1/organizations/members/{user_id}/warehouse-access",
    tag = "Auth & Organization",
    security(("bearerAuth" = [])),
    request_body = SetWarehouseAccessRequest,
    responses((status = 200, body = MemberWarehouseAccessResponse))
)]
pub async fn set_member_warehouse_access(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(target_user_id): Path<String>,
    Json(req): Json<SetWarehouseAccessRequest>,
) -> Result<Json<MemberWarehouseAccessResponse>, ApiError> {
    require_permission(&ctx, Permission::MemberManage)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;

    // Verify target user belongs to the caller's organization (prevents cross-tenant assignment)
    let exists: Option<(String,)> = sqlx::query_as(
        r#"SELECT id FROM "member" WHERE "organizationId" = $1 AND "userId" = $2"#,
    )
    .bind(ctx.organization_id.to_string())
    .bind(&target_user_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    if exists.is_none() {
        return Err(ApiError::NotFound(format!(
            "User '{target_user_id}' is not a member of this organization"
        )));
    }

    // Verify all warehouses belong to the caller's organization
    for wh_id in &req.warehouse_ids {
        let wh_exists: Option<(Uuid,)> = sqlx::query_as(
            r#"SELECT id FROM warehouses WHERE id = $1 AND organization_id = $2"#,
        )
        .bind(wh_id)
        .bind(ctx.organization_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
        if wh_exists.is_none() {
            return Err(ApiError::Forbidden(format!(
                "Warehouse {wh_id} does not belong to this organization"
            )));
        }
    }

    sqlx::query(
        r#"DELETE FROM warehouse_access WHERE organization_id = $1 AND user_id = $2"#,
    )
    .bind(ctx.organization_id)
    .bind(&target_user_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    for wh_id in &req.warehouse_ids {
        sqlx::query(
            r#"
            INSERT INTO warehouse_access (organization_id, warehouse_id, user_id, granted_by)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (warehouse_id, user_id) DO NOTHING
            "#,
        )
        .bind(ctx.organization_id)
        .bind(wh_id)
        .bind(&target_user_id)
        .bind(&ctx.user_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    sqlx::query(
        r#"
        INSERT INTO audit_logs (id, organization_id, actor_user_id, operation, entity_type, entity_id, after_value, request_id)
        VALUES ($1, $2, $3, 'warehouse_access.set', 'member', $4, $5, $6)
        "#,
    )
    .bind(Uuid::now_v7())
    .bind(ctx.organization_id)
    .bind(&ctx.user_id)
    .bind(&target_user_id)
    .bind(serde_json::json!({ "warehouse_ids": req.warehouse_ids }))
    .bind(&ctx.request_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(MemberWarehouseAccessResponse {
        user_id: target_user_id,
        organization_id: ctx.organization_id,
        warehouse_ids: req.warehouse_ids,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/audit-logs",
    tag = "Auth & Organization",
    security(("bearerAuth" = [])),
    params(AuditFilterQuery),
    responses((status = 200, body = PaginatedResponse<AuditLogEntry>))
)]
pub async fn list_audit_logs(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Query(filter): Query<AuditFilterQuery>,
) -> Result<Json<PaginatedResponse<AuditLogEntry>>, ApiError> {
    require_permission(&ctx, Permission::AuditRead)?;
    let (page, per_page, limit, offset) = filter.pagination.normalized();

    let total: (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*)::bigint
        FROM audit_logs
        WHERE organization_id = $1
          AND ($2::text IS NULL OR entity_type = $2)
          AND ($3::text IS NULL OR actor_user_id = $3)
        "#,
    )
    .bind(ctx.organization_id)
    .bind(&filter.entity_type)
    .bind(&filter.actor_user_id)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let rows: Vec<(
        Uuid,
        Uuid,
        String,
        String,
        String,
        String,
        Option<serde_json::Value>,
        Option<serde_json::Value>,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        SELECT id, organization_id, actor_user_id, operation, entity_type, entity_id, before_value, after_value, occurred_at
        FROM audit_logs
        WHERE organization_id = $1
          AND ($2::text IS NULL OR entity_type = $2)
          AND ($3::text IS NULL OR actor_user_id = $3)
        ORDER BY occurred_at DESC
        LIMIT $4 OFFSET $5
        "#,
    )
    .bind(ctx.organization_id)
    .bind(&filter.entity_type)
    .bind(&filter.actor_user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let entries = rows
        .into_iter()
        .map(
            |(id, organization_id, actor_user_id, operation, entity_type, entity_id, before_value, after_value, occurred_at)| {
                AuditLogEntry {
                    id,
                    organization_id,
                    actor_user_id,
                    operation,
                    entity_type,
                    entity_id,
                    before_value,
                    after_value,
                    occurred_at,
                }
            },
        )
        .collect();

    Ok(Json(PaginatedResponse::new(
        entries,
        page,
        per_page,
        total.0,
    )))
}
