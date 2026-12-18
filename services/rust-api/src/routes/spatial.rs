use crate::auth::{begin_tenant_tx, require_permission, require_warehouse_access, AppState, AuthUser};
use crate::outbox::enqueue_outbox_event;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::{DateTime, Utc};
use shared::{
    ApiError, Dimensions3D, EventCategory, EventEnvelope, Permission, Point3D, Rotation3D,
};
use spatial::{
    validate_layout, CreateOrUpdateLayoutRequest, GridConfiguration, LayoutValidationResult,
    SpatialObject, SpatialObjectType, StorageLocation, WarehouseLayout, WarehouseLayoutSummary,
};
use sqlx::PgPool;
use uuid::Uuid;

pub async fn load_warehouse_dims(
    pool: &PgPool,
    org_id: Uuid,
    warehouse_id: Uuid,
) -> Result<(Dimensions3D, i32), ApiError> {
    let row: Option<(f64, f64, f64, i32)> = sqlx::query_as(
        r#"SELECT width_m, height_m, depth_m, floors_count FROM warehouses WHERE id = $1 AND organization_id = $2"#,
    )
    .bind(warehouse_id)
    .bind(org_id)
    .fetch_optional(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let (width_m, height_m, depth_m, floors_count) =
        row.ok_or_else(|| ApiError::NotFound(format!("Warehouse {warehouse_id} not found")))?;
    Ok((
        Dimensions3D {
            width_m,
            height_m,
            depth_m,
        },
        floors_count,
    ))
}

pub async fn load_layout_full(
    pool: &PgPool,
    org_id: Uuid,
    warehouse_id: Uuid,
    layout_id: Option<Uuid>,
) -> Result<WarehouseLayout, ApiError> {
    let (dims, floors_count) = load_warehouse_dims(pool, org_id, warehouse_id).await?;

    let layout_row: Option<(Uuid, i32, String, bool, f64, serde_json::Value)> = match layout_id {
        Some(lid) => {
            sqlx::query_as(
                r#"
                SELECT id, version, name, is_active, cell_size_m, validation_json
                FROM warehouse_layouts
                WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3
                "#,
            )
            .bind(lid)
            .bind(warehouse_id)
            .bind(org_id)
            .fetch_optional(pool)
            .await
            .map_err(anyhow::Error::from)?
        }
        None => {
            sqlx::query_as(
                r#"
                SELECT id, version, name, is_active, cell_size_m, validation_json
                FROM warehouse_layouts
                WHERE warehouse_id = $1 AND organization_id = $2
                ORDER BY is_active DESC, version DESC
                LIMIT 1
                "#,
            )
            .bind(warehouse_id)
            .bind(org_id)
            .fetch_optional(pool)
            .await
            .map_err(anyhow::Error::from)?
        }
    };

    let (lid, version, name, is_active, cell_size_m, validation_json) =
        layout_row.ok_or_else(|| ApiError::NotFound("Warehouse layout not found".to_string()))?;

    #[derive(sqlx::FromRow)]
    struct SpatialObjectRow {
        id: Uuid,
        code: String,
        name: String,
        object_type: String,
        floor: i32,
        parent_id: Option<Uuid>,
        pos_x: f64,
        pos_y: f64,
        pos_z: f64,
        width_m: f64,
        height_m: f64,
        depth_m: f64,
        rot_x: f64,
        rot_y: f64,
        rot_z: f64,
        walkable: bool,
        restricted: bool,
        max_weight_kg: Option<f64>,
        max_volume_m3: Option<f64>,
        shelves_count: Option<i32>,
        metadata: serde_json::Value,
    }

    let obj_rows: Vec<SpatialObjectRow> = sqlx::query_as(
        r#"
        SELECT id, code, name, object_type, floor, parent_id,
               pos_x, pos_y, pos_z, width_m, height_m, depth_m,
               rot_x, rot_y, rot_z, walkable, restricted,
               max_weight_kg, max_volume_m3, shelves_count, metadata
        FROM spatial_objects
        WHERE layout_id = $1 AND organization_id = $2
        ORDER BY floor ASC, code ASC
        "#,
    )
    .bind(lid)
    .bind(org_id)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let objects: Vec<SpatialObject> = obj_rows
        .into_iter()
        .map(|r| SpatialObject {
            id: r.id,
            code: r.code,
            name: r.name,
            object_type: match r.object_type.as_str() {
                "zone" => SpatialObjectType::Zone,
                "aisle" => SpatialObjectType::Aisle,
                "rack" => SpatialObjectType::Rack,
                "shelf" => SpatialObjectType::Shelf,
                "bin" => SpatialObjectType::Bin,
                "entrance" => SpatialObjectType::Entrance,
                "exit" => SpatialObjectType::Exit,
                "loading_area" => SpatialObjectType::LoadingArea,
                "restricted_area" => SpatialObjectType::RestrictedArea,
                "walkable_space" => SpatialObjectType::WalkableSpace,
                _ => SpatialObjectType::Obstacle,
            },
            floor: r.floor,
            parent_id: r.parent_id,
            position: Point3D::new(r.pos_x, r.pos_y, r.pos_z),
            dimensions: Dimensions3D {
                width_m: r.width_m,
                height_m: r.height_m,
                depth_m: r.depth_m,
            },
            rotation_deg: Rotation3D {
                x: r.rot_x,
                y: r.rot_y,
                z: r.rot_z,
            },
            walkable: r.walkable,
            restricted: r.restricted,
            max_weight_kg: r.max_weight_kg,
            max_volume_m3: r.max_volume_m3,
            shelves_count: r.shelves_count,
            metadata: r.metadata,
        })
        .collect();

    #[derive(sqlx::FromRow)]
    struct StorageLocationRow {
        id: Uuid,
        code: String,
        rack_object_id: Option<Uuid>,
        floor: i32,
        shelf_level: i32,
        bin_index: i32,
        pos_x: f64,
        pos_y: f64,
        pos_z: f64,
        width_m: f64,
        height_m: f64,
        depth_m: f64,
        access_x: f64,
        access_y: f64,
        access_z: f64,
        capacity_units: i32,
        occupied_units: i32,
        max_weight_kg: Option<f64>,
        is_restricted: bool,
    }

    let loc_rows: Vec<StorageLocationRow> = sqlx::query_as(
        r#"
        SELECT id, code, rack_object_id, floor, shelf_level, bin_index,
               pos_x, pos_y, pos_z, width_m, height_m, depth_m,
               access_x, access_y, access_z, capacity_units, occupied_units,
               max_weight_kg, is_restricted
        FROM storage_locations
        WHERE layout_id = $1 AND organization_id = $2
        ORDER BY code ASC
        "#,
    )
    .bind(lid)
    .bind(org_id)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let storage_locations: Vec<StorageLocation> = loc_rows
        .into_iter()
        .map(|r| StorageLocation {
            id: r.id,
            code: r.code,
            rack_object_id: r.rack_object_id,
            floor: r.floor,
            shelf_level: r.shelf_level,
            bin_index: r.bin_index,
            position: Point3D::new(r.pos_x, r.pos_y, r.pos_z),
            dimensions: Dimensions3D {
                width_m: r.width_m,
                height_m: r.height_m,
                depth_m: r.depth_m,
            },
            access_point: Point3D::new(r.access_x, r.access_y, r.access_z),
            capacity_units: r.capacity_units,
            occupied_units: r.occupied_units,
            max_weight_kg: r.max_weight_kg,
            is_restricted: r.is_restricted,
        })
        .collect();

    let validation: LayoutValidationResult =
        serde_json::from_value(validation_json).unwrap_or_default();

    Ok(WarehouseLayout {
        layout_id: lid,
        warehouse_id,
        organization_id: org_id,
        version,
        name,
        is_active,
        dimensions: dims,
        grid: GridConfiguration {
            cell_size_m,
            cols: (dims.width_m / cell_size_m).ceil() as i32,
            rows: (dims.depth_m / cell_size_m).ceil() as i32,
            floors: floors_count,
            floor_height_m: dims.height_m / (floors_count.max(1) as f64),
        },
        objects,
        storage_locations,
        validation,
    })
}

async fn persist_layout_contents(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    org_id: Uuid,
    warehouse_id: Uuid,
    layout_id: Uuid,
    objects: &[SpatialObject],
    locations: &[StorageLocation],
) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM storage_locations WHERE layout_id = $1 AND organization_id = $2")
        .bind(layout_id)
        .bind(org_id)
        .execute(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?;

    sqlx::query("DELETE FROM spatial_objects WHERE layout_id = $1 AND organization_id = $2")
        .bind(layout_id)
        .bind(org_id)
        .execute(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?;

    for obj in objects {
        sqlx::query(
            r#"
            INSERT INTO spatial_objects (
                id, organization_id, warehouse_id, layout_id, code, name, object_type,
                floor, parent_id, pos_x, pos_y, pos_z, width_m, height_m, depth_m,
                rot_x, rot_y, rot_z, walkable, restricted, max_weight_kg, max_volume_m3,
                shelves_count, metadata
            )
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24)
            "#,
        )
        .bind(obj.id)
        .bind(org_id)
        .bind(warehouse_id)
        .bind(layout_id)
        .bind(&obj.code)
        .bind(&obj.name)
        .bind(obj.object_type.as_str())
        .bind(obj.floor)
        .bind(obj.parent_id)
        .bind(obj.position.x)
        .bind(obj.position.y)
        .bind(obj.position.z)
        .bind(obj.dimensions.width_m)
        .bind(obj.dimensions.height_m)
        .bind(obj.dimensions.depth_m)
        .bind(obj.rotation_deg.x)
        .bind(obj.rotation_deg.y)
        .bind(obj.rotation_deg.z)
        .bind(obj.walkable)
        .bind(obj.restricted)
        .bind(obj.max_weight_kg)
        .bind(obj.max_volume_m3)
        .bind(obj.shelves_count)
        .bind(&obj.metadata)
        .execute(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    for loc in locations {
        sqlx::query(
            r#"
            INSERT INTO storage_locations (
                id, organization_id, warehouse_id, layout_id, rack_object_id, code,
                floor, shelf_level, bin_index, pos_x, pos_y, pos_z,
                width_m, height_m, depth_m, access_x, access_y, access_z,
                capacity_units, occupied_units, max_weight_kg, is_restricted
            )
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22)
            "#,
        )
        .bind(loc.id)
        .bind(org_id)
        .bind(warehouse_id)
        .bind(layout_id)
        .bind(loc.rack_object_id)
        .bind(&loc.code)
        .bind(loc.floor)
        .bind(loc.shelf_level)
        .bind(loc.bin_index)
        .bind(loc.position.x)
        .bind(loc.position.y)
        .bind(loc.position.z)
        .bind(loc.dimensions.width_m)
        .bind(loc.dimensions.height_m)
        .bind(loc.dimensions.depth_m)
        .bind(loc.access_point.x)
        .bind(loc.access_point.y)
        .bind(loc.access_point.z)
        .bind(loc.capacity_units)
        .bind(loc.occupied_units)
        .bind(loc.max_weight_kg)
        .bind(loc.is_restricted)
        .execute(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    Ok(())
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/layouts",
    tag = "Spatial Layouts",
    security(("bearerAuth" = [])),
    responses((status = 200, body = Vec<WarehouseLayoutSummary>))
)]
pub async fn list_layouts(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> Result<Json<Vec<WarehouseLayoutSummary>>, ApiError> {
    require_permission(&ctx, Permission::LayoutRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let rows: Vec<(Uuid, Uuid, i32, String, bool, DateTime<Utc>)> = sqlx::query_as(
        r#"
        SELECT id, warehouse_id, version, name, is_active, created_at
        FROM warehouse_layouts
        WHERE warehouse_id = $1 AND organization_id = $2
        ORDER BY version DESC
        "#,
    )
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    Ok(Json(
        rows.into_iter()
            .map(|r| WarehouseLayoutSummary {
                layout_id: r.0,
                warehouse_id: r.1,
                version: r.2,
                name: r.3,
                is_active: r.4,
                created_at: r.5,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/layouts",
    tag = "Spatial Layouts",
    security(("bearerAuth" = [])),
    request_body = CreateOrUpdateLayoutRequest,
    responses((status = 201, body = WarehouseLayout))
)]
pub async fn create_layout(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<CreateOrUpdateLayoutRequest>,
) -> Result<(StatusCode, Json<WarehouseLayout>), ApiError> {
    require_permission(&ctx, Permission::LayoutWrite)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let (dims, floors_count) = load_warehouse_dims(&state.pool, ctx.organization_id, warehouse_id).await?;
    let validation = validate_layout(
        dims,
        floors_count,
        req.cell_size_m,
        &req.objects,
        &req.storage_locations,
    );

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let next_ver: (i32,) = sqlx::query_as(
        r#"SELECT COALESCE(MAX(version), 0) + 1 FROM warehouse_layouts WHERE warehouse_id = $1"#,
    )
    .bind(warehouse_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let layout_id = Uuid::now_v7();
    let val_json = serde_json::to_value(&validation).unwrap_or_default();

    sqlx::query(
        r#"
        INSERT INTO warehouse_layouts (id, organization_id, warehouse_id, version, name, is_active, cell_size_m, validation_json, created_by)
        VALUES ($1, $2, $3, $4, $5, FALSE, $6, $7, $8)
        "#,
    )
    .bind(layout_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(next_ver.0)
    .bind(req.name.trim())
    .bind(req.cell_size_m)
    .bind(val_json)
    .bind(&ctx.user_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    persist_layout_contents(
        &mut tx,
        ctx.organization_id,
        warehouse_id,
        layout_id,
        &req.objects,
        &req.storage_locations,
    )
    .await?;

    tx.commit().await.map_err(anyhow::Error::from)?;

    let full = load_layout_full(&state.pool, ctx.organization_id, warehouse_id, Some(layout_id)).await?;
    Ok((StatusCode::CREATED, Json(full)))
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/layouts/{layout_id}",
    tag = "Spatial Layouts",
    security(("bearerAuth" = [])),
    responses((status = 200, body = WarehouseLayout))
)]
pub async fn get_layout(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, layout_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<WarehouseLayout>, ApiError> {
    require_permission(&ctx, Permission::LayoutRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    Ok(Json(
        load_layout_full(&state.pool, ctx.organization_id, warehouse_id, Some(layout_id)).await?,
    ))
}

#[utoipa::path(
    put,
    path = "/api/v1/warehouses/{warehouse_id}/layouts/{layout_id}",
    tag = "Spatial Layouts",
    security(("bearerAuth" = [])),
    request_body = CreateOrUpdateLayoutRequest,
    responses((status = 200, body = WarehouseLayout))
)]
pub async fn update_layout(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, layout_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<CreateOrUpdateLayoutRequest>,
) -> Result<Json<WarehouseLayout>, ApiError> {
    require_permission(&ctx, Permission::LayoutWrite)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let (dims, floors_count) = load_warehouse_dims(&state.pool, ctx.organization_id, warehouse_id).await?;
    let validation = validate_layout(
        dims,
        floors_count,
        req.cell_size_m,
        &req.objects,
        &req.storage_locations,
    );

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let version_row: Option<(i32, bool)> = sqlx::query_as(
        r#"SELECT version, is_active FROM warehouse_layouts WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3 FOR UPDATE"#,
    )
    .bind(layout_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let (version, is_active) =
        version_row.ok_or_else(|| ApiError::NotFound("Warehouse layout not found".to_string()))?;

    if is_active && !validation.valid {
        return Err(ApiError::Unprocessable(
            "Active layout cannot be updated with validation errors".to_string(),
        ));
    }

    sqlx::query(
        r#"UPDATE warehouse_layouts SET name = $1, cell_size_m = $2, validation_json = $3, updated_at = NOW() WHERE id = $4"#,
    )
    .bind(req.name.trim())
    .bind(req.cell_size_m)
    .bind(serde_json::to_value(&validation).unwrap_or_default())
    .bind(layout_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    persist_layout_contents(
        &mut tx,
        ctx.organization_id,
        warehouse_id,
        layout_id,
        &req.objects,
        &req.storage_locations,
    )
    .await?;

    if is_active {
        let env = EventEnvelope::new(
            EventCategory::LayoutUpdated,
            ctx.organization_id,
            warehouse_id,
            Some(ctx.user_id.clone()),
            serde_json::json!({
                "layout_id": layout_id,
                "version": version,
                "change_summary": "Active layout updated",
                "published": true
            }),
        );
        enqueue_outbox_event(&mut tx, &env).await.map_err(anyhow::Error::from)?;
    }

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(
        load_layout_full(&state.pool, ctx.organization_id, warehouse_id, Some(layout_id)).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/layouts/{layout_id}/publish",
    tag = "Spatial Layouts",
    security(("bearerAuth" = [])),
    responses((status = 200, body = WarehouseLayout))
)]
pub async fn publish_layout(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, layout_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<WarehouseLayout>, ApiError> {
    require_permission(&ctx, Permission::LayoutWrite)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let full = load_layout_full(&state.pool, ctx.organization_id, warehouse_id, Some(layout_id)).await?;
    let validation = validate_layout(
        full.dimensions,
        full.grid.floors,
        full.grid.cell_size_m,
        &full.objects,
        &full.storage_locations,
    );
    if !validation.valid {
        return Err(ApiError::Unprocessable(format!(
            "Cannot publish layout with {} validation error(s): {}",
            validation.errors.len(),
            validation
                .errors
                .first()
                .map(|e| e.message.as_str())
                .unwrap_or("invalid layout")
        )));
    }

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    sqlx::query(
        r#"UPDATE warehouse_layouts SET is_active = FALSE WHERE warehouse_id = $1 AND organization_id = $2 AND is_active = TRUE"#,
    )
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    sqlx::query(
        r#"UPDATE warehouse_layouts SET is_active = TRUE, validation_json = $1, updated_at = NOW() WHERE id = $2 AND warehouse_id = $3"#,
    )
    .bind(serde_json::to_value(&validation).unwrap_or_default())
    .bind(layout_id)
    .bind(warehouse_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let env = EventEnvelope::new(
        EventCategory::LayoutUpdated,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "layout_id": layout_id,
            "version": full.version,
            "change_summary": format!("Published layout v{}", full.version),
            "published": true
        }),
    );
    enqueue_outbox_event(&mut tx, &env).await.map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(
        load_layout_full(&state.pool, ctx.organization_id, warehouse_id, Some(layout_id)).await?,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/layouts/{layout_id}/duplicate",
    tag = "Spatial Layouts",
    security(("bearerAuth" = [])),
    responses((status = 201, body = WarehouseLayout))
)]
pub async fn duplicate_layout(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, layout_id)): Path<(Uuid, Uuid)>,
) -> Result<(StatusCode, Json<WarehouseLayout>), ApiError> {
    require_permission(&ctx, Permission::LayoutWrite)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let src = load_layout_full(&state.pool, ctx.organization_id, warehouse_id, Some(layout_id)).await?;
    let mut id_map = std::collections::HashMap::new();
    for o in &src.objects {
        id_map.insert(o.id, Uuid::now_v7());
    }
    let objects: Vec<SpatialObject> = src
        .objects
        .into_iter()
        .map(|mut o| {
            o.id = id_map[&o.id];
            o.parent_id = o.parent_id.and_then(|pid| id_map.get(&pid).copied());
            o
        })
        .collect();
    let locations: Vec<StorageLocation> = src
        .storage_locations
        .into_iter()
        .map(|mut l| {
            l.id = Uuid::now_v7();
            l.rack_object_id = l.rack_object_id.and_then(|rid| id_map.get(&rid).copied());
            l
        })
        .collect();

    create_layout(
        State(state),
        AuthUser(ctx),
        Path(warehouse_id),
        Json(CreateOrUpdateLayoutRequest {
            name: format!("{} (Copy)", src.name),
            cell_size_m: src.grid.cell_size_m,
            objects,
            storage_locations: locations,
        }),
    )
    .await
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/layouts/validate",
    tag = "Spatial Layouts",
    security(("bearerAuth" = [])),
    request_body = CreateOrUpdateLayoutRequest,
    responses((status = 200, body = LayoutValidationResult))
)]
pub async fn validate_layout_dry_run(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<CreateOrUpdateLayoutRequest>,
) -> Result<Json<LayoutValidationResult>, ApiError> {
    require_permission(&ctx, Permission::LayoutRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let (dims, floors_count) =
        load_warehouse_dims(&state.pool, ctx.organization_id, warehouse_id).await?;
    Ok(Json(validate_layout(
        dims,
        floors_count,
        req.cell_size_m,
        &req.objects,
        &req.storage_locations,
    )))
}
