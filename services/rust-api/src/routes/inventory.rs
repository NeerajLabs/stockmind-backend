use crate::auth::{begin_tenant_tx, require_permission, require_warehouse_access, AppState, AuthUser};
use crate::outbox::enqueue_outbox_event;
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, NaiveDate, Utc};
use inventory::{
    export_batches_csv, parse_inventory_csv, Category, CreateBatchRequest, CreateCategoryRequest,
    CreateProductRequest, CreateReservationRequest, CreateSupplierRequest, CsvImportResult,
    InventoryBatch, InventoryReport, Product, StockAdjustmentRequest, StockMovement,
    StockReservation, StockTransferRequest, Supplier,
};
use serde::Deserialize;
use shared::{
    ApiError, EventCategory, EventEnvelope, PaginatedResponse, PaginationParams, Permission,
};
use utoipa::IntoParams;
use uuid::Uuid;

#[derive(Debug, Deserialize, IntoParams)]
pub struct ProductQuery {
    pub q: Option<String>,
    pub category_id: Option<Uuid>,
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct BatchQuery {
    pub product_id: Option<Uuid>,
    pub expiring_within_days: Option<i32>,
    #[serde(default)]
    pub low_stock_only: bool,
    #[serde(flatten)]
    pub pagination: PaginationParams,
}

fn parse_idempotency_key(headers: &HeaderMap) -> Result<Option<Uuid>, ApiError> {
    match headers.get("Idempotency-Key").and_then(|v| v.to_str().ok()) {
        Some(raw) if !raw.trim().is_empty() => Ok(Some(Uuid::parse_str(raw.trim()).map_err(
            |_| ApiError::Validation("Idempotency-Key must be a valid UUID".to_string()),
        )?)),
        _ => Ok(None),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/categories",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    responses((status = 200, body = Vec<Category>))
)]
pub async fn list_categories(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
) -> Result<Json<Vec<Category>>, ApiError> {
    require_permission(&ctx, Permission::InventoryRead)?;
    let rows: Vec<(Uuid, Uuid, String, Option<String>)> = sqlx::query_as(
        r#"SELECT id, organization_id, name, description FROM categories WHERE organization_id = $1 ORDER BY name ASC"#,
    )
    .bind(ctx.organization_id)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    Ok(Json(
        rows.into_iter()
            .map(|(id, organization_id, name, description)| Category {
                id,
                organization_id,
                name,
                description,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/categories",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    request_body = CreateCategoryRequest,
    responses((status = 201, body = Category))
)]
pub async fn create_category(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Json(req): Json<CreateCategoryRequest>,
) -> Result<(StatusCode, Json<Category>), ApiError> {
    require_permission(&ctx, Permission::InventoryWrite)?;
    let id = Uuid::now_v7();
    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    sqlx::query(
        r#"INSERT INTO categories (id, organization_id, name, description) VALUES ($1, $2, $3, $4)"#,
    )
    .bind(id)
    .bind(ctx.organization_id)
    .bind(req.name.trim())
    .bind(&req.description)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok((
        StatusCode::CREATED,
        Json(Category {
            id,
            organization_id: ctx.organization_id,
            name: req.name.trim().to_string(),
            description: req.description,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/suppliers",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    responses((status = 200, body = Vec<Supplier>))
)]
pub async fn list_suppliers(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
) -> Result<Json<Vec<Supplier>>, ApiError> {
    require_permission(&ctx, Permission::InventoryRead)?;
    let rows: Vec<(Uuid, Uuid, String, Option<String>, Option<String>)> = sqlx::query_as(
        r#"SELECT id, organization_id, name, contact_email, phone FROM suppliers WHERE organization_id = $1 ORDER BY name ASC"#,
    )
    .bind(ctx.organization_id)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    Ok(Json(
        rows.into_iter()
            .map(|(id, organization_id, name, contact_email, phone)| Supplier {
                id,
                organization_id,
                name,
                contact_email,
                phone,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/suppliers",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    request_body = CreateSupplierRequest,
    responses((status = 201, body = Supplier))
)]
pub async fn create_supplier(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Json(req): Json<CreateSupplierRequest>,
) -> Result<(StatusCode, Json<Supplier>), ApiError> {
    require_permission(&ctx, Permission::InventoryWrite)?;
    let id = Uuid::now_v7();
    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    sqlx::query(
        r#"INSERT INTO suppliers (id, organization_id, name, contact_email, phone) VALUES ($1, $2, $3, $4, $5)"#,
    )
    .bind(id)
    .bind(ctx.organization_id)
    .bind(req.name.trim())
    .bind(&req.contact_email)
    .bind(&req.phone)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok((
        StatusCode::CREATED,
        Json(Supplier {
            id,
            organization_id: ctx.organization_id,
            name: req.name.trim().to_string(),
            contact_email: req.contact_email,
            phone: req.phone,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/products",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    params(ProductQuery),
    responses((status = 200, body = PaginatedResponse<Product>))
)]
pub async fn list_products(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Query(query): Query<ProductQuery>,
) -> Result<Json<PaginatedResponse<Product>>, ApiError> {
    require_permission(&ctx, Permission::InventoryRead)?;
    let (page, per_page, limit, offset) = query.pagination.normalized();
    let search = query.q.as_ref().map(|s| format!("%{}%", s.trim()));

    let total: (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*)::bigint
        FROM products
        WHERE organization_id = $1
          AND ($2::uuid IS NULL OR category_id = $2)
          AND ($3::text IS NULL OR sku ILIKE $3 OR name ILIKE $3 OR COALESCE(barcode, '') ILIKE $3)
        "#,
    )
    .bind(ctx.organization_id)
    .bind(query.category_id)
    .bind(&search)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let rows: Vec<(
        Uuid,
        Uuid,
        String,
        Option<String>,
        String,
        Option<Uuid>,
        Option<Uuid>,
        i32,
        i32,
        f64,
        f64,
        f64,
    )> = sqlx::query_as(
        r#"
        SELECT id, organization_id, sku, barcode, name, category_id, supplier_id,
               low_stock_threshold, expiry_warning_days, weight_kg, volume_m3, retrieval_frequency
        FROM products
        WHERE organization_id = $1
          AND ($2::uuid IS NULL OR category_id = $2)
          AND ($3::text IS NULL OR sku ILIKE $3 OR name ILIKE $3 OR COALESCE(barcode, '') ILIKE $3)
        ORDER BY name ASC
        LIMIT $4 OFFSET $5
        "#,
    )
    .bind(ctx.organization_id)
    .bind(query.category_id)
    .bind(&search)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let products = rows
        .into_iter()
        .map(|r| Product {
            id: r.0,
            organization_id: r.1,
            sku: r.2,
            barcode: r.3,
            name: r.4,
            category_id: r.5,
            supplier_id: r.6,
            low_stock_threshold: r.7,
            expiry_warning_days: r.8,
            weight_kg: r.9,
            volume_m3: r.10,
            retrieval_frequency: r.11,
        })
        .collect();

    Ok(Json(PaginatedResponse::new(
        products,
        page,
        per_page,
        total.0,
    )))
}

#[utoipa::path(
    post,
    path = "/api/v1/products",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    request_body = CreateProductRequest,
    responses((status = 201, body = Product))
)]
pub async fn create_product(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Json(req): Json<CreateProductRequest>,
) -> Result<(StatusCode, Json<Product>), ApiError> {
    require_permission(&ctx, Permission::InventoryWrite)?;
    if req.sku.trim().is_empty() || req.name.trim().is_empty() {
        return Err(ApiError::Validation("SKU and product name are required".to_string()));
    }

    let id = Uuid::now_v7();
    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    sqlx::query(
        r#"
        INSERT INTO products (id, organization_id, sku, barcode, name, category_id, supplier_id, low_stock_threshold, expiry_warning_days, weight_kg, volume_m3)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
        "#,
    )
    .bind(id)
    .bind(ctx.organization_id)
    .bind(req.sku.trim())
    .bind(&req.barcode)
    .bind(req.name.trim())
    .bind(req.category_id)
    .bind(req.supplier_id)
    .bind(req.low_stock_threshold)
    .bind(req.expiry_warning_days)
    .bind(req.weight_kg)
    .bind(req.volume_m3)
    .execute(&mut *tx)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(ref db_err) if db_err.code().as_deref() == Some("23505") => {
            ApiError::Conflict(format!("Product SKU '{}' already exists", req.sku))
        }
        other => ApiError::Internal(other.into()),
    })?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok((
        StatusCode::CREATED,
        Json(Product {
            id,
            organization_id: ctx.organization_id,
            sku: req.sku.trim().to_string(),
            barcode: req.barcode,
            name: req.name.trim().to_string(),
            category_id: req.category_id,
            supplier_id: req.supplier_id,
            low_stock_threshold: req.low_stock_threshold,
            expiry_warning_days: req.expiry_warning_days,
            weight_kg: req.weight_kg,
            volume_m3: req.volume_m3,
            retrieval_frequency: 1.0,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/batches",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    params(BatchQuery),
    responses((status = 200, body = PaginatedResponse<InventoryBatch>))
)]
pub async fn list_batches(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Query(query): Query<BatchQuery>,
) -> Result<Json<PaginatedResponse<InventoryBatch>>, ApiError> {
    require_permission(&ctx, Permission::InventoryRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    let (page, per_page, limit, offset) = query.pagination.normalized();

    let rows: Vec<(
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        Option<Uuid>,
        String,
        Option<NaiveDate>,
        Option<NaiveDate>,
        i32,
        i32,
        i32,
        i32,
    )> = sqlx::query_as(
        r#"
        SELECT b.id, b.organization_id, b.warehouse_id, b.product_id, b.location_id,
               b.batch_number, b.manufacturing_date, b.expiry_date,
               b.available_qty, b.reserved_qty, b.damaged_qty, b.expired_qty
        FROM inventory_batches b
        JOIN products p ON p.id = b.product_id
        WHERE b.organization_id = $1
          AND b.warehouse_id = $2
          AND ($3::uuid IS NULL OR b.product_id = $3)
          AND ($4::int IS NULL OR (b.expiry_date IS NOT NULL AND b.expiry_date <= CURRENT_DATE + $4))
          AND (NOT $5 OR b.available_qty <= p.low_stock_threshold)
        ORDER BY b.expiry_date ASC NULLS LAST, b.created_at ASC
        LIMIT $6 OFFSET $7
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(query.product_id)
    .bind(query.expiring_within_days)
    .bind(query.low_stock_only)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let batches: Vec<InventoryBatch> = rows
        .into_iter()
        .map(|r| InventoryBatch {
            id: r.0,
            organization_id: r.1,
            warehouse_id: r.2,
            product_id: r.3,
            location_id: r.4,
            batch_number: r.5,
            manufacturing_date: r.6,
            expiry_date: r.7,
            available_qty: r.8,
            reserved_qty: r.9,
            damaged_qty: r.10,
            expired_qty: r.11,
        })
        .collect();

    let total: (i64,) = sqlx::query_as(
        r#"SELECT COUNT(*)::bigint FROM inventory_batches WHERE organization_id = $1 AND warehouse_id = $2"#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    Ok(Json(PaginatedResponse::new(
        batches,
        page,
        per_page,
        total.0,
    )))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/batches",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    request_body = CreateBatchRequest,
    responses((status = 201, body = InventoryBatch))
)]
pub async fn create_batch(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    headers: HeaderMap,
    Json(req): Json<CreateBatchRequest>,
) -> Result<(StatusCode, Json<InventoryBatch>), ApiError> {
    require_permission(&ctx, Permission::InventoryWrite)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    if req.initial_qty <= 0 || req.batch_number.trim().is_empty() {
        return Err(ApiError::Validation(
            "Batch number and positive initial_qty are required".to_string(),
        ));
    }
    let idem_key = parse_idempotency_key(&headers)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    if let Some(key) = idem_key {
        if let Some((body,)) = sqlx::query_as::<_, (serde_json::Value,)>(
            r#"SELECT response_body FROM idempotency_keys WHERE organization_id = $1 AND scope = 'batch.create' AND idempotency_key = $2"#,
        )
        .bind(ctx.organization_id)
        .bind(key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?
        {
            let cached: InventoryBatch = serde_json::from_value(body).map_err(anyhow::Error::from)?;
            return Ok((StatusCode::CREATED, Json(cached)));
        }
    }

    let sku_row: Option<(String,)> = sqlx::query_as(
        r#"SELECT sku FROM products WHERE id = $1 AND organization_id = $2"#,
    )
    .bind(req.product_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    let (sku,) = sku_row.ok_or_else(|| ApiError::NotFound("Product not found".to_string()))?;

    let batch_id = Uuid::now_v7();
    sqlx::query(
        r#"
        INSERT INTO inventory_batches (id, organization_id, warehouse_id, product_id, location_id, batch_number, manufacturing_date, expiry_date, available_qty)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
        "#,
    )
    .bind(batch_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(req.product_id)
    .bind(req.location_id)
    .bind(req.batch_number.trim())
    .bind(req.manufacturing_date)
    .bind(req.expiry_date)
    .bind(req.initial_qty)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    sqlx::query(
        r#"
        INSERT INTO stock_movements (id, organization_id, warehouse_id, batch_id, movement_type, quantity_delta, to_location_id, reason, actor_user_id, idempotency_key)
        VALUES ($1,$2,$3,$4,'receive',$5,$6,'Initial batch receipt',$7,$8)
        "#,
    )
    .bind(Uuid::now_v7())
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(batch_id)
    .bind(req.initial_qty)
    .bind(req.location_id)
    .bind(&ctx.user_id)
    .bind(idem_key)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let batch = InventoryBatch {
        id: batch_id,
        organization_id: ctx.organization_id,
        warehouse_id,
        product_id: req.product_id,
        location_id: req.location_id,
        batch_number: req.batch_number.trim().to_string(),
        manufacturing_date: req.manufacturing_date,
        expiry_date: req.expiry_date,
        available_qty: req.initial_qty,
        reserved_qty: 0,
        damaged_qty: 0,
        expired_qty: 0,
    };

    let env = EventEnvelope::new(
        EventCategory::InventoryUpdated,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "product_id": req.product_id,
            "sku": sku,
            "batch_id": batch_id,
            "location_id": req.location_id,
            "available_qty": batch.available_qty,
            "reserved_qty": 0,
            "damaged_qty": 0,
            "expired_qty": 0,
            "delta": req.initial_qty,
            "movement_type": "receive"
        }),
    );
    enqueue_outbox_event(&mut tx, &env).await.map_err(anyhow::Error::from)?;

    if let Some(key) = idem_key {
        sqlx::query(
            r#"INSERT INTO idempotency_keys (organization_id, scope, idempotency_key, response_status, response_body) VALUES ($1,'batch.create',$2,201,$3)"#,
        )
        .bind(ctx.organization_id)
        .bind(key)
        .bind(serde_json::to_value(&batch).unwrap_or_default())
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok((StatusCode::CREATED, Json(batch)))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/adjustments",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    request_body = StockAdjustmentRequest,
    responses((status = 200, body = StockMovement))
)]
pub async fn adjust_stock(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    headers: HeaderMap,
    Json(req): Json<StockAdjustmentRequest>,
) -> Result<Json<StockMovement>, ApiError> {
    require_permission(&ctx, Permission::InventoryWrite)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    let idem_key = parse_idempotency_key(&headers)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    if let Some(key) = idem_key {
        if let Some((body,)) = sqlx::query_as::<_, (serde_json::Value,)>(
            r#"SELECT response_body FROM idempotency_keys WHERE organization_id = $1 AND scope = 'inventory.adjust' AND idempotency_key = $2"#,
        )
        .bind(ctx.organization_id)
        .bind(key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?
        {
            let cached: StockMovement = serde_json::from_value(body).map_err(anyhow::Error::from)?;
            return Ok(Json(cached));
        }
    }

    let row: Option<(Uuid, Option<Uuid>, String, i32, i32, i32, i32)> = sqlx::query_as(
        r#"
        SELECT b.product_id, b.location_id, p.sku, b.available_qty, b.reserved_qty, b.damaged_qty, b.expired_qty
        FROM inventory_batches b
        JOIN products p ON p.id = b.product_id
        WHERE b.id = $1 AND b.warehouse_id = $2 AND b.organization_id = $3
        FOR UPDATE OF b
        "#,
    )
    .bind(req.batch_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let (product_id, location_id, sku, avail, reserved, damaged, expired) =
        row.ok_or_else(|| ApiError::NotFound("Batch not found in warehouse".to_string()))?;

    let before_json = serde_json::json!({
        "available_qty": avail, "reserved_qty": reserved, "damaged_qty": damaged, "expired_qty": expired
    });

    let mut batch = InventoryBatch {
        id: req.batch_id,
        organization_id: ctx.organization_id,
        warehouse_id,
        product_id,
        location_id,
        batch_number: String::new(),
        manufacturing_date: None,
        expiry_date: None,
        available_qty: avail,
        reserved_qty: reserved,
        damaged_qty: damaged,
        expired_qty: expired,
    };
    batch.apply_adjustment(req.adjustment_type, req.quantity_delta)?;

    sqlx::query(
        r#"UPDATE inventory_batches SET available_qty = $1, damaged_qty = $2, expired_qty = $3, updated_at = NOW() WHERE id = $4"#,
    )
    .bind(batch.available_qty)
    .bind(batch.damaged_qty)
    .bind(batch.expired_qty)
    .bind(req.batch_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let movement_id = Uuid::now_v7();
    let now = Utc::now();
    sqlx::query(
        r#"
        INSERT INTO stock_movements (id, organization_id, warehouse_id, batch_id, movement_type, quantity_delta, from_location_id, reason, actor_user_id, idempotency_key, created_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
        "#,
    )
    .bind(movement_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(req.batch_id)
    .bind(req.adjustment_type.as_str())
    .bind(req.quantity_delta)
    .bind(location_id)
    .bind(&req.reason)
    .bind(&ctx.user_id)
    .bind(idem_key)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let after_json = serde_json::json!({
        "available_qty": batch.available_qty, "reserved_qty": batch.reserved_qty, "damaged_qty": batch.damaged_qty, "expired_qty": batch.expired_qty
    });

    sqlx::query(
        r#"INSERT INTO audit_logs (id, organization_id, actor_user_id, operation, entity_type, entity_id, before_value, after_value, request_id) VALUES ($1,$2,$3,'inventory.adjust','batch',$4,$5,$6,$7)"#,
    )
    .bind(Uuid::now_v7())
    .bind(ctx.organization_id)
    .bind(&ctx.user_id)
    .bind(req.batch_id.to_string())
    .bind(before_json)
    .bind(after_json)
    .bind(&ctx.request_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let env = EventEnvelope::new(
        EventCategory::InventoryUpdated,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "product_id": product_id,
            "sku": sku,
            "batch_id": req.batch_id,
            "location_id": location_id,
            "available_qty": batch.available_qty,
            "reserved_qty": batch.reserved_qty,
            "damaged_qty": batch.damaged_qty,
            "expired_qty": batch.expired_qty,
            "delta": req.quantity_delta,
            "movement_type": req.adjustment_type.as_str()
        }),
    );
    enqueue_outbox_event(&mut tx, &env).await.map_err(anyhow::Error::from)?;

    let movement = StockMovement {
        id: movement_id,
        organization_id: ctx.organization_id,
        warehouse_id,
        batch_id: req.batch_id,
        movement_type: req.adjustment_type.as_str().to_string(),
        quantity_delta: req.quantity_delta,
        from_location_id: location_id,
        to_location_id: None,
        reason: Some(req.reason),
        actor_user_id: ctx.user_id.clone(),
        created_at: now,
    };

    if let Some(key) = idem_key {
        sqlx::query(
            r#"INSERT INTO idempotency_keys (organization_id, scope, idempotency_key, response_status, response_body) VALUES ($1,'inventory.adjust',$2,200,$3)"#,
        )
        .bind(ctx.organization_id)
        .bind(key)
        .bind(serde_json::to_value(&movement).unwrap_or_default())
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(Json(movement))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/transfers",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    request_body = StockTransferRequest,
    responses((status = 200, body = StockMovement))
)]
pub async fn transfer_stock(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<StockTransferRequest>,
) -> Result<Json<StockMovement>, ApiError> {
    require_permission(&ctx, Permission::InventoryTransfer)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    if req.quantity <= 0 {
        return Err(ApiError::Validation("Transfer quantity must be positive".to_string()));
    }
    let dest_wh = req.to_warehouse_id.unwrap_or(warehouse_id);
    require_warehouse_access(&ctx, dest_wh)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let row: Option<(Uuid, Option<Uuid>, String, Option<NaiveDate>, Option<NaiveDate>, i32, String)> =
        sqlx::query_as(
            r#"
            SELECT b.product_id, b.location_id, b.batch_number, b.manufacturing_date, b.expiry_date, b.available_qty, p.sku
            FROM inventory_batches b
            JOIN products p ON p.id = b.product_id
            WHERE b.id = $1 AND b.warehouse_id = $2 AND b.organization_id = $3
            FOR UPDATE OF b
            "#,
        )
        .bind(req.batch_id)
        .bind(warehouse_id)
        .bind(ctx.organization_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

    let (product_id, from_loc, batch_number, mfg, exp, avail, sku) =
        row.ok_or_else(|| ApiError::NotFound("Source batch not found".to_string()))?;

    if avail < req.quantity {
        return Err(ApiError::Conflict(format!(
            "Insufficient stock to transfer: available {avail}, requested {}",
            req.quantity
        )));
    }

    sqlx::query(
        r#"UPDATE inventory_batches SET available_qty = available_qty - $1, updated_at = NOW() WHERE id = $2"#,
    )
    .bind(req.quantity)
    .bind(req.batch_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let dest_batch_num = if dest_wh == warehouse_id {
        format!("{batch_number}-T{}", &Uuid::now_v7().simple().to_string()[..6])
    } else {
        batch_number.clone()
    };

    let dest_batch_id = Uuid::now_v7();
    sqlx::query(
        r#"
        INSERT INTO inventory_batches (id, organization_id, warehouse_id, product_id, location_id, batch_number, manufacturing_date, expiry_date, available_qty)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
        ON CONFLICT (organization_id, warehouse_id, product_id, batch_number)
        DO UPDATE SET available_qty = inventory_batches.available_qty + EXCLUDED.available_qty, location_id = EXCLUDED.location_id, updated_at = NOW()
        "#,
    )
    .bind(dest_batch_id)
    .bind(ctx.organization_id)
    .bind(dest_wh)
    .bind(product_id)
    .bind(req.to_location_id)
    .bind(dest_batch_num)
    .bind(mfg)
    .bind(exp)
    .bind(req.quantity)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let movement_id = Uuid::now_v7();
    let now = Utc::now();
    sqlx::query(
        r#"
        INSERT INTO stock_movements (id, organization_id, warehouse_id, batch_id, movement_type, quantity_delta, from_location_id, to_location_id, reason, actor_user_id, created_at)
        VALUES ($1,$2,$3,$4,'transfer_out',$5,$6,$7,$8,$9,$10)
        "#,
    )
    .bind(movement_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(req.batch_id)
    .bind(-req.quantity)
    .bind(from_loc)
    .bind(req.to_location_id)
    .bind(&req.reason)
    .bind(&ctx.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let env = EventEnvelope::new(
        EventCategory::InventoryUpdated,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "product_id": product_id,
            "sku": sku,
            "batch_id": req.batch_id,
            "location_id": from_loc,
            "available_qty": avail - req.quantity,
            "reserved_qty": 0,
            "damaged_qty": 0,
            "expired_qty": 0,
            "delta": -req.quantity,
            "movement_type": "transfer_out"
        }),
    );
    enqueue_outbox_event(&mut tx, &env).await.map_err(anyhow::Error::from)?;

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(StockMovement {
        id: movement_id,
        organization_id: ctx.organization_id,
        warehouse_id,
        batch_id: req.batch_id,
        movement_type: "transfer_out".to_string(),
        quantity_delta: -req.quantity,
        from_location_id: from_loc,
        to_location_id: Some(req.to_location_id),
        reason: req.reason,
        actor_user_id: ctx.user_id,
        created_at: now,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/reservations",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    request_body = CreateReservationRequest,
    responses((status = 201, body = StockReservation))
)]
pub async fn create_reservation(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<CreateReservationRequest>,
) -> Result<(StatusCode, Json<StockReservation>), ApiError> {
    if !ctx.has_permission(Permission::InventoryWrite) && !ctx.has_permission(Permission::TaskAssign) {
        return Err(ApiError::Forbidden("Requires inventory_write or task_assign".to_string()));
    }
    require_warehouse_access(&ctx, warehouse_id)?;
    if req.quantity <= 0 {
        return Err(ApiError::Validation("Quantity must be positive".to_string()));
    }

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let row: Option<(Uuid, i32, i32)> = sqlx::query_as(
        r#"SELECT product_id, available_qty, reserved_qty FROM inventory_batches WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3 FOR UPDATE"#,
    )
    .bind(req.batch_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let (product_id, avail, _reserved) =
        row.ok_or_else(|| ApiError::NotFound("Batch not found".to_string()))?;
    if avail < req.quantity {
        return Err(ApiError::Conflict(format!(
            "Insufficient available stock for batch {}: requested {} units, available {} units.",
            req.batch_id, req.quantity, avail
        )));
    }

    sqlx::query(
        r#"UPDATE inventory_batches SET available_qty = available_qty - $1, reserved_qty = reserved_qty + $1, updated_at = NOW() WHERE id = $2"#,
    )
    .bind(req.quantity)
    .bind(req.batch_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let res_id = Uuid::now_v7();
    let now = Utc::now();
    sqlx::query(
        r#"INSERT INTO stock_reservations (id, organization_id, warehouse_id, batch_id, task_id, quantity, status, created_by, created_at) VALUES ($1,$2,$3,$4,$5,$6,'active',$7,$8)"#,
    )
    .bind(res_id)
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(req.batch_id)
    .bind(req.task_id)
    .bind(req.quantity)
    .bind(&ctx.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let env = EventEnvelope::new(
        EventCategory::InventoryReserved,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "reservation_id": res_id,
            "product_id": product_id,
            "batch_id": req.batch_id,
            "quantity": req.quantity,
            "task_id": req.task_id
        }),
    );
    enqueue_outbox_event(&mut tx, &env).await.map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok((
        StatusCode::CREATED,
        Json(StockReservation {
            id: res_id,
            batch_id: req.batch_id,
            task_id: req.task_id,
            quantity: req.quantity,
            status: "active".to_string(),
            created_at: now,
        }),
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/reservations/{reservation_id}/release",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    responses((status = 200, body = StockReservation))
)]
pub async fn release_reservation(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path((warehouse_id, reservation_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<StockReservation>, ApiError> {
    if !ctx.has_permission(Permission::InventoryWrite) && !ctx.has_permission(Permission::TaskAssign) {
        return Err(ApiError::Forbidden("Requires inventory_write or task_assign".to_string()));
    }
    require_warehouse_access(&ctx, warehouse_id)?;

    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let row: Option<(Uuid, Option<Uuid>, i32, String, DateTime<Utc>)> = sqlx::query_as(
        r#"SELECT batch_id, task_id, quantity, status, created_at FROM stock_reservations WHERE id = $1 AND warehouse_id = $2 AND organization_id = $3 FOR UPDATE"#,
    )
    .bind(reservation_id)
    .bind(warehouse_id)
    .bind(ctx.organization_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    let (batch_id, task_id, quantity, status, created_at) =
        row.ok_or_else(|| ApiError::NotFound("Reservation not found".to_string()))?;
    if status != "active" {
        return Err(ApiError::Conflict(format!("Reservation is already '{status}'")));
    }

    sqlx::query(
        r#"UPDATE inventory_batches SET available_qty = available_qty + $1, reserved_qty = reserved_qty - $1, updated_at = NOW() WHERE id = $2 AND reserved_qty >= $1"#,
    )
    .bind(quantity)
    .bind(batch_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    sqlx::query(r#"UPDATE stock_reservations SET status = 'released', updated_at = NOW() WHERE id = $1"#)
        .bind(reservation_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

    let env = EventEnvelope::new(
        EventCategory::InventoryReleased,
        ctx.organization_id,
        warehouse_id,
        Some(ctx.user_id.clone()),
        serde_json::json!({
            "reservation_id": reservation_id,
            "batch_id": batch_id,
            "quantity": quantity
        }),
    );
    enqueue_outbox_event(&mut tx, &env).await.map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(StockReservation {
        id: reservation_id,
        batch_id,
        task_id,
        quantity,
        status: "released".to_string(),
        created_at,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/movements",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    params(PaginationParams),
    responses((status = 200, body = PaginatedResponse<StockMovement>))
)]
pub async fn list_movements(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Query(pagination): Query<PaginationParams>,
) -> Result<Json<PaginatedResponse<StockMovement>>, ApiError> {
    require_permission(&ctx, Permission::InventoryRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;
    let (page, per_page, limit, offset) = pagination.normalized();

    let total: (i64,) = sqlx::query_as(
        r#"SELECT COUNT(*)::bigint FROM stock_movements WHERE organization_id = $1 AND warehouse_id = $2"#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let rows: Vec<(
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        String,
        i32,
        Option<Uuid>,
        Option<Uuid>,
        Option<String>,
        String,
        DateTime<Utc>,
    )> = sqlx::query_as(
        r#"
        SELECT id, organization_id, warehouse_id, batch_id, movement_type, quantity_delta,
               from_location_id, to_location_id, reason, actor_user_id, created_at
        FROM stock_movements
        WHERE organization_id = $1 AND warehouse_id = $2
        ORDER BY created_at DESC
        LIMIT $3 OFFSET $4
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let items = rows
        .into_iter()
        .map(|r| StockMovement {
            id: r.0,
            organization_id: r.1,
            warehouse_id: r.2,
            batch_id: r.3,
            movement_type: r.4,
            quantity_delta: r.5,
            from_location_id: r.6,
            to_location_id: r.7,
            reason: r.8,
            actor_user_id: r.9,
            created_at: r.10,
        })
        .collect();

    Ok(Json(PaginatedResponse::new(items, page, per_page, total.0)))
}

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/inventory/import-csv",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    responses((status = 200, body = CsvImportResult))
)]
pub async fn import_inventory_csv(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    body: String,
) -> Result<Json<CsvImportResult>, ApiError> {
    require_permission(&ctx, Permission::InventoryImportExport)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let (rows, errors) = parse_inventory_csv(&body);
    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;
    let mut imported = 0i64;

    for row in rows {
        let product_id = Uuid::now_v7();
        let pid: (Uuid,) = sqlx::query_as(
            r#"
            INSERT INTO products (id, organization_id, sku, barcode, name)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (organization_id, sku) DO UPDATE SET name = EXCLUDED.name
            RETURNING id
            "#,
        )
        .bind(product_id)
        .bind(ctx.organization_id)
        .bind(&row.sku)
        .bind(&row.barcode)
        .bind(&row.product_name)
        .fetch_one(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        sqlx::query(
            r#"
            INSERT INTO inventory_batches (id, organization_id, warehouse_id, product_id, batch_number, manufacturing_date, expiry_date, available_qty)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
            ON CONFLICT (organization_id, warehouse_id, product_id, batch_number)
            DO UPDATE SET available_qty = inventory_batches.available_qty + EXCLUDED.available_qty, updated_at = NOW()
            "#,
        )
        .bind(Uuid::now_v7())
        .bind(ctx.organization_id)
        .bind(warehouse_id)
        .bind(pid.0)
        .bind(&row.batch_number)
        .bind(row.manufacturing_date)
        .bind(row.expiry_date)
        .bind(row.quantity)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;

        imported += 1;
    }

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok(Json(CsvImportResult {
        imported_rows: imported,
        skipped_rows: errors.len() as i64,
        errors,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/inventory/export-csv",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    responses((status = 200, content_type = "text/csv", body = String))
)]
pub async fn export_inventory_csv(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    require_permission(&ctx, Permission::InventoryImportExport)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let rows: Vec<(
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        Option<Uuid>,
        String,
        Option<NaiveDate>,
        Option<NaiveDate>,
        i32,
        i32,
        i32,
        i32,
    )> = sqlx::query_as(
        r#"
        SELECT id, organization_id, warehouse_id, product_id, location_id,
               batch_number, manufacturing_date, expiry_date,
               available_qty, reserved_qty, damaged_qty, expired_qty
        FROM inventory_batches
        WHERE organization_id = $1 AND warehouse_id = $2
        ORDER BY batch_number ASC
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_all(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let batches: Vec<InventoryBatch> = rows
        .into_iter()
        .map(|r| InventoryBatch {
            id: r.0,
            organization_id: r.1,
            warehouse_id: r.2,
            product_id: r.3,
            location_id: r.4,
            batch_number: r.5,
            manufacturing_date: r.6,
            expiry_date: r.7,
            available_qty: r.8,
            reserved_qty: r.9,
            damaged_qty: r.10,
            expired_qty: r.11,
        })
        .collect();

    let csv_str = export_batches_csv(&batches).map_err(|e| ApiError::Internal(anyhow::anyhow!(e)))?;
    Ok((
        [(header::CONTENT_TYPE, "text/csv; charset=utf-8")],
        csv_str,
    ))
}

#[utoipa::path(
    get,
    path = "/api/v1/warehouses/{warehouse_id}/inventory/report",
    tag = "Inventory",
    security(("bearerAuth" = [])),
    responses((status = 200, body = InventoryReport))
)]
pub async fn inventory_report(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
) -> Result<Json<InventoryReport>, ApiError> {
    require_permission(&ctx, Permission::InventoryRead)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    let stats: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        r#"
        SELECT
            COUNT(DISTINCT b.product_id)::bigint,
            COUNT(b.id)::bigint,
            COALESCE(SUM(b.available_qty), 0)::bigint,
            COALESCE(SUM(b.reserved_qty), 0)::bigint,
            COALESCE(SUM(b.damaged_qty), 0)::bigint,
            COALESCE(SUM(b.expired_qty), 0)::bigint
        FROM inventory_batches b
        WHERE b.organization_id = $1 AND b.warehouse_id = $2
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let exp_soon: (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*)::bigint
        FROM inventory_batches b
        JOIN products p ON p.id = b.product_id
        WHERE b.organization_id = $1 AND b.warehouse_id = $2
          AND b.available_qty > 0
          AND b.expiry_date IS NOT NULL
          AND b.expiry_date <= CURRENT_DATE + p.expiry_warning_days
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    let low_stock: (i64,) = sqlx::query_as(
        r#"
        SELECT COUNT(*)::bigint FROM (
            SELECT p.id
            FROM products p
            JOIN inventory_batches b ON b.product_id = p.id
            WHERE b.organization_id = $1 AND b.warehouse_id = $2
            GROUP BY p.id, p.low_stock_threshold
            HAVING COALESCE(SUM(b.available_qty), 0) <= p.low_stock_threshold
        ) sub
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_one(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;

    Ok(Json(InventoryReport {
        warehouse_id,
        total_products: stats.0,
        total_batches: stats.1,
        total_available_units: stats.2,
        total_reserved_units: stats.3,
        total_damaged_units: stats.4,
        total_expired_units: stats.5,
        expiring_soon_batches: exp_soon.0,
        low_stock_products: low_stock.0,
    }))
}
