use rust_api::auth::{AppState, JwksVerifier, PgAuthRepository};
use rust_api::config::AppConfig;
use rust_api::metrics::AppMetrics;
use rust_api::openapi::build_openapi_and_router;
use sqlx::postgres::PgPoolOptions;
use std::fs;
use std::path::Path;
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Arc::new(AppConfig::from_env()?);
    let pool = PgPoolOptions::new().connect_lazy(&config.database_url)?;
    let state = AppState {
        config: config.clone(),
        pool: pool.clone(),
        jwks: JwksVerifier::new(
            config.better_auth_jwks_url.clone(),
            config.better_auth_issuer.clone(),
            config.better_auth_audience.clone(),
        ),
        auth_repo: Arc::new(PgAuthRepository { pool }),
        metrics: Arc::new(AppMetrics::default()),
        http_client: reqwest::Client::new(),
    };

    let (_, api) = build_openapi_and_router(state);
    let json_str = serde_json::to_string_pretty(&api)?;
    let yaml_str = serde_yaml::to_string(&api)?;

    let out_dir = Path::new("contracts/generated");
    fs::create_dir_all(out_dir)?;
    fs::write(out_dir.join("rust-utoipa-openapi.json"), json_str)?;
    fs::write(out_dir.join("rust-utoipa-openapi.yaml"), yaml_str)?;
    println!("Exported Utoipa OpenAPI 3.1 specs to contracts/generated/ ({} paths)", api.paths.paths.len());
    Ok(())
}
