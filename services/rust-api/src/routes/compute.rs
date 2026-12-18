use crate::auth::{begin_tenant_tx, require_permission, require_warehouse_access, AppState, AuthUser};
use crate::routes::spatial::load_layout_full;
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::Utc;
use optimization::{
    optimize_placement, ConfirmPlacementRequest, ConfirmPlacementResponse, PlacementItemInput,
    PlacementOptimizationRequest, PlacementOptimizationResponse,
};
use pathfinding::{
    plan_multi_item_route, plan_single_route, run_route_benchmark, MultiItemRouteRequest,
    MultiItemRouteResponse, RouteBenchmarkRequest, RouteBenchmarkResponse, RoutePlanRequest,
    RoutePlanResponse,
};
use shared::{ApiError, Dimensions3D, Permission, Point3D};
use simulation::{run_simulation, SimulationRequest, SimulationResult};
use spatial::{SpatialObjectType, StorageLocation, WarehouseGrid};
use std::collections::HashMap;
use uuid::Uuid;

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/routes/plan",
    tag = "Route Planning",
    security(("bearerAuth" = [])),
    request_body = RoutePlanRequest,
    responses((status = 200, body = RoutePlanResponse))
)]
pub async fn plan_route(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<RoutePlanRequest>,
) -> Result<Json<RoutePlanResponse>, ApiError> {
    require_permission(&ctx, Permission::PathfindingRun)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let layout = load_layout_full(&state.pool, ctx.organization_id, warehouse_id, None).await?;
    let dest = layout
        .storage_locations
        .iter()
        .find(|l| l.id == req.destination_location_id)
        .ok_or_else(|| {
            ApiError::NotFound(format!(
                "Storage location {} not found in active layout",
                req.destination_location_id
            ))
        })?;

    let grid = WarehouseGrid::from_layout(
        layout.dimensions,
        layout.grid.floors,
        layout.grid.cell_size_m,
        &layout.objects,
    )
    .map_err(ApiError::Unprocessable)?;

    let res = plan_single_route(
        warehouse_id,
        layout.version,
        &grid,
        req.algorithm,
        req.start,
        dest,
        req.include_trace,
        req.allow_diagonal,
    );
    state.metrics.record_pathfinding(res.execution_duration_ms);
    Ok(Json(res))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/routes/multi-item",
    tag = "Route Planning",
    security(("bearerAuth" = [])),
    request_body = MultiItemRouteRequest,
    responses((status = 200, body = MultiItemRouteResponse))
)]
pub async fn plan_multi_route(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<MultiItemRouteRequest>,
) -> Result<Json<MultiItemRouteResponse>, ApiError> {
    require_permission(&ctx, Permission::PathfindingRun)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    if req.destination_location_ids.is_empty() || req.destination_location_ids.len() > 50 {
        return Err(ApiError::Validation(
            "destination_location_ids must contain between 1 and 50 items".to_string(),
        ));
    }

    let layout = load_layout_full(&state.pool, ctx.organization_id, warehouse_id, None).await?;
    let loc_map: HashMap<Uuid, &StorageLocation> =
        layout.storage_locations.iter().map(|l| (l.id, l)).collect();

    let mut targets = Vec::with_capacity(req.destination_location_ids.len());
    for id in &req.destination_location_ids {
        let loc = loc_map.get(id).copied().ok_or_else(|| {
            ApiError::NotFound(format!("Storage location {id} not found in layout"))
        })?;
        targets.push(loc);
    }

    let grid = WarehouseGrid::from_layout(
        layout.dimensions,
        layout.grid.floors,
        layout.grid.cell_size_m,
        &layout.objects,
    )
    .map_err(ApiError::Unprocessable)?;

    let res = plan_multi_item_route(
        warehouse_id,
        layout.version,
        &grid,
        req.algorithm,
        req.start,
        &targets,
        req.return_to_start,
        req.include_trace,
    );
    state
        .metrics
        .record_pathfinding(res.total_execution_duration_ms);
    Ok(Json(res))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/routes/benchmark",
    tag = "Route Planning",
    security(("bearerAuth" = [])),
    request_body = RouteBenchmarkRequest,
    responses((status = 200, body = RouteBenchmarkResponse))
)]
pub async fn benchmark_routes(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<RouteBenchmarkRequest>,
) -> Result<Json<RouteBenchmarkResponse>, ApiError> {
    require_permission(&ctx, Permission::PathfindingRun)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    if req.destination_location_ids.is_empty() || req.destination_location_ids.len() > 25 {
        return Err(ApiError::Validation(
            "destination_location_ids must contain between 1 and 25 items".to_string(),
        ));
    }

    let layout = load_layout_full(&state.pool, ctx.organization_id, warehouse_id, None).await?;
    let loc_map: HashMap<Uuid, &StorageLocation> =
        layout.storage_locations.iter().map(|l| (l.id, l)).collect();
    let mut targets = Vec::with_capacity(req.destination_location_ids.len());
    for id in &req.destination_location_ids {
        targets.push(
            loc_map
                .get(id)
                .copied()
                .ok_or_else(|| ApiError::NotFound(format!("Location {id} not found")))?,
        );
    }

    let grid = WarehouseGrid::from_layout(
        layout.dimensions,
        layout.grid.floors,
        layout.grid.cell_size_m,
        &layout.objects,
    )
    .map_err(ApiError::Unprocessable)?;

    Ok(Json(run_route_benchmark(
        warehouse_id,
        layout.version,
        &grid,
        req.start,
        &targets,
    )))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/optimization/placement",
    tag = "Placement Optimization",
    security(("bearerAuth" = [])),
    request_body = PlacementOptimizationRequest,
    responses((status = 200, body = PlacementOptimizationResponse))
)]
pub async fn run_placement_optimization(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<PlacementOptimizationRequest>,
) -> Result<Json<PlacementOptimizationResponse>, ApiError> {
    require_permission(&ctx, Permission::OptimizationRun)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let layout = load_layout_full(&state.pool, ctx.organization_id, warehouse_id, None).await?;
    let dispatch_point = layout
        .objects
        .iter()
        .find(|o| matches!(o.object_type, SpatialObjectType::LoadingArea | SpatialObjectType::Exit))
        .map(|o| o.position)
        .unwrap_or(Point3D::new(0.0, 0.0, 0.0));

    let today = Utc::now().date_naive();
    let rows: Vec<(
        Uuid,
        String,
        Option<Uuid>,
        f64,
        Option<chrono::NaiveDate>,
        i32,
        f64,
        f64,
    )> = sqlx::query_as(
        r#"
        SELECT DISTINCT ON (p.id)
               p.id, p.sku, b.location_id, p.retrieval_frequency,
               b.expiry_date, GREATEST(b.available_qty, 1), p.weight_kg, p.volume_m3
        FROM products p
        JOIN inventory_batches b ON b.product_id = p.id
        WHERE p.organization_id = $1 AND b.warehouse_id = $2 AND b.available_qty > 0
        ORDER BY p.id, b.expiry_date ASC NULLS LAST
        LIMIT 500
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let items: Vec<PlacementItemInput> = rows
        .into_iter()
        .map(|(product_id, sku, current_location_id, freq, exp, qty, weight_kg, vol)| {
            let side = vol.cbrt().max(0.2);
            PlacementItemInput {
                product_id,
                sku,
                current_location_id,
                retrieval_frequency: freq,
                days_until_expiry: exp.map(|d| (d - today).num_days()),
                quantity: qty,
                weight_kg,
                dimensions: Dimensions3D {
                    width_m: side,
                    height_m: side,
                    depth_m: side,
                },
                requires_unrestricted: true,
            }
        })
        .collect();

    let result = optimize_placement(
        warehouse_id,
        &items,
        &layout.storage_locations,
        dispatch_point,
        &req,
    )?;
    state.metrics.record_optimization();

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    sqlx::query(
        r#"
        INSERT INTO optimization_runs (id, organization_id, warehouse_id, strategy, request_json, result_json, created_by)
        VALUES ($1,$2,$3,$4,$5,$6,$7)
        "#,
    )
    .bind(result.run_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(format!("{:?}", result.strategy).to_lowercase())
    .bind(serde_json::to_value(&req).unwrap_or_default())
    .bind(serde_json::to_value(&result).unwrap_or_default())
    .bind(&ctx.user_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(result))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/optimization/runs/{run_id}/confirm",
    tag = "Placement Optimization",
    security(("bearerAuth" = [])),
    request_body = ConfirmPlacementRequest,
    responses((status = 200, body = ConfirmPlacementResponse))
)]
pub async fn confirm_placement_optimization(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, run_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<ConfirmPlacementRequest>,
) -> Result<Json<ConfirmPlacementResponse>, ApiError> {
    require_permission(&ctx, Permission::OptimizationApply)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let row: Option<(serde_json::Value, bool)> = sqlx::query_as(
        r#"SELECT result_json, applied FROM optimization_runs WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3 FOR UPDATE"#,
    )
    .bind(run_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let (result_json, applied) =
        row.ok_or_else(|| ApiError::NotFound("Optimization run not found".to_string()))?;
    if applied {
        return Err(ApiError::Conflict(
            "Optimization run recommendations have already been applied".to_string(),
        ));
    }

    let result: PlacementOptimizationResponse =
        serde_json::from_value(result_json).map_err(anyhow::Error::from)?;

    let approved_set: std::collections::HashSet<Uuid> = req.approved_product_ids.into_iter().collect();
    let mut applied_count = 0usize;

    for rec in result.recommendations {
        if !approved_set.contains(&rec.product_id) {
            continue;
        }
        let updated = sqlx::query(
            r#"UPDATE inventory_batches SET location_id = $1, updated_at = NOW() WHERE organization_id = $2 AND warehouse_id = $3 AND product_id = $4"#,
        )
        .bind(rec.recommended_location_id)
        .bind(ctx.organization_id)
        .bind(warehouse_id)
        .bind(rec.product_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
        if updated.rows_affected() > 0 {
            applied_count += 1;
        }
    }

    sqlx::query(
        r#"UPDATE optimization_runs SET applied = TRUE, applied_by = $1, applied_at = NOW() WHERE id = $2"#,
    )
    .bind(&ctx.user_id)
    .bind(run_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    sqlx::query(
        r#"INSERT INTO audit_logs (id, organization_id, actor_user_id, operation, entity_type, entity_id, after_value, request_id) VALUES ($1,$2,$3,'optimization.confirm','optimization_run',$4,$5,$6)"#,
    )
    .bind(Uuid::now_v7())
    .bind(ctx.organization_id)
    .bind(&ctx.user_id)
    .bind(run_id.to_string())
    .bind(serde_json::json!({ "applied_count": applied_count }))
    .bind(&ctx.request_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(ConfirmPlacementResponse {
        run_id,
        applied_count,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/simulations",
    tag = "Simulation",
    security(("bearerAuth" = [])),
    request_body = SimulationRequest,
    responses((status = 200, body = SimulationResult))
)]
pub async fn create_simulation(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<SimulationRequest>,
) -> Result<Json<SimulationResult>, ApiError> {
    require_permission(&ctx, Permission::SimulationRun)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let result = run_simulation(warehouse_id, &req)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    sqlx::query(
        r#"
        INSERT INTO simulation_runs (id, organization_id, warehouse_id, scenario_name, seed, request_json, result_json, created_by)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
        "#,
    )
    .bind(result.run_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(&req.scenario_name)
    .bind(req.seed as i64)
    .bind(serde_json::to_value(&req).unwrap_or_default())
    .bind(serde_json::to_value(&result).unwrap_or_default())
    .bind(&ctx.user_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(result))
}
