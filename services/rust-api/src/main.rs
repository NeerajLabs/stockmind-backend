use rust_api::auth::{AppState, JwksVerifier, PgAuthRepository};
use rust_api::config::AppConfig;
use rust_api::metrics::AppMetrics;
use rust_api::openapi::build_openapi_and_router;
use rust_api::outbox::run_outbox_worker;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use tokio::sync::watch;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,rust_api=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer().json())
        .init();

    let config = Arc::new(AppConfig::from_env()?);
    let pool = PgPoolOptions::new()
        .max_connections(config.db_max_connections)
        .min_connections(config.db_min_connections)
        .connect_lazy(&config.database_url)?;

    let jwks = JwksVerifier::new(
        config.better_auth_jwks_url.clone(),
        config.better_auth_issuer.clone(),
        config.better_auth_audience.clone(),
    );
    let auth_repo = Arc::new(PgAuthRepository { pool: pool.clone() });
    let metrics = Arc::new(AppMetrics::default());
    let http_client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;

    let state = AppState {
        config: config.clone(),
        pool,
        jwks,
        auth_repo,
        metrics,
        http_client,
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let outbox_state = state.clone();
    let outbox_handle = tokio::spawn(async move {
        run_outbox_worker(outbox_state, shutdown_rx).await;
    });

    let (app, _) = build_openapi_and_router(state);
    let addr = format!("{}:{}", config.host, config.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!(address = %addr, "StockMind Rust API listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("Shutdown signal received");
            let _ = shutdown_tx.send(true);
        })
        .await?;

    let _ = outbox_handle.await;
    Ok(())
}
