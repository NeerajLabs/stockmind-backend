use crate::auth::AppState;
use crate::middleware::{build_cors_layer, rate_limit_middleware, request_context_middleware, RateLimiter};
use crate::routes::{ai, automation, compute, inventory, org, spatial, system, warehouses};
use axum::{extract::DefaultBodyLimit, middleware, routing::get, Json, Router};
use tower_http::timeout::TimeoutLayer;
use utoipa::{
    openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme},
    Modify, OpenApi,
};
use utoipa_axum::{router::OpenApiRouter, routes};

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "bearerAuth",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
            components.add_security_scheme(
                "internalHmac",
                SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("X-Internal-Signature"))),
            );
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "StockMind Intelligent Inventory & Warehouse Management API",
        version = "1.0.0",
        description = "API-first OpenAPI 3.1 specification for StockMind backend."
    ),
    modifiers(&SecurityAddon)
)]
pub struct ApiDoc;

pub fn build_openapi_and_router(state: AppState) -> (Router, utoipa::openapi::OpenApi) {
    let limiter = RateLimiter::new(state.config.rate_limit_rps, state.config.rate_limit_burst);
    let cors = build_cors_layer(&state.config.cors_allowed_origins);
    let max_body = state.config.max_body_bytes;
    let metrics = state.metrics.clone();

    let (router, api) = OpenApiRouter::with_openapi(ApiDoc::openapi())
        // System
        .routes(routes!(system::health))
        .routes(routes!(system::ready))
        .routes(routes!(system::metrics))
        // Auth & Organization
        .routes(routes!(org::get_me))
        .routes(routes!(org::list_members))
        .routes(routes!(org::set_member_warehouse_access))
        .routes(routes!(org::list_audit_logs))
        // Warehouses
        .routes(routes!(warehouses::list_warehouses, warehouses::create_warehouse))
        .routes(routes!(warehouses::get_warehouse))
        .routes(routes!(warehouses::create_realtime_token))
        // Spatial Layouts
        .routes(routes!(spatial::list_layouts, spatial::create_layout))
        .routes(routes!(spatial::get_layout, spatial::update_layout))
        .routes(routes!(spatial::publish_layout))
        .routes(routes!(spatial::duplicate_layout))
        .routes(routes!(spatial::validate_layout_dry_run))
        // Inventory
        .routes(routes!(inventory::list_categories, inventory::create_category))
        .routes(routes!(inventory::list_suppliers, inventory::create_supplier))
        .routes(routes!(inventory::list_products, inventory::create_product))
        .routes(routes!(inventory::list_batches, inventory::create_batch))
        .routes(routes!(inventory::adjust_stock))
        .routes(routes!(inventory::transfer_stock))
        .routes(routes!(inventory::create_reservation))
        .routes(routes!(inventory::release_reservation))
        .routes(routes!(inventory::list_movements))
        .routes(routes!(inventory::import_inventory_csv))
        .routes(routes!(inventory::export_inventory_csv))
        .routes(routes!(inventory::inventory_report))
        // Compute: Pathfinding, Optimization & Simulation
        .routes(routes!(compute::plan_route))
        .routes(routes!(compute::plan_multi_route))
        .routes(routes!(compute::benchmark_routes))
        .routes(routes!(compute::run_placement_optimization))
        .routes(routes!(compute::confirm_placement_optimization))
        .routes(routes!(compute::create_simulation))
        // Expiry, Alerts & Tasks
        .routes(routes!(automation::list_alerts))
        .routes(routes!(automation::acknowledge_alert))
        .routes(routes!(automation::resolve_alert))
        .routes(routes!(automation::fefo_recommendations))
        .routes(routes!(automation::scheduled_expiry_check))
        .routes(routes!(automation::list_tasks, automation::create_task))
        .routes(routes!(automation::accept_task))
        .routes(routes!(automation::update_task_progress))
        .routes(routes!(automation::complete_task))
        .routes(routes!(automation::cancel_task))
        .routes(routes!(automation::review_task))
        .routes(routes!(automation::report_worker_position))
        // AI Intelligence & RAG
        .routes(routes!(ai::ai_query))
        .routes(routes!(ai::ingest_document))
        .with_state(state)
        .split_for_parts();

    let api_json = api.clone();
    let app = router
        .route(
            "/api/v1/openapi.json",
            get(move || async move { Json(api_json) }),
        )
        .layer(DefaultBodyLimit::max(max_body))
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            std::time::Duration::from_secs(30),
        ))
        .layer(middleware::from_fn_with_state(limiter, rate_limit_middleware))
        .layer(middleware::from_fn_with_state(metrics, request_context_middleware))
        .layer(cors);

    (app, api)
}
