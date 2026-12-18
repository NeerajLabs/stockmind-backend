use std::env;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub app_env: String,
    pub host: String,
    pub port: u16,
    pub database_url: String,
    pub db_max_connections: u32,
    pub db_min_connections: u32,
    pub cors_allowed_origins: Vec<String>,
    pub max_body_bytes: usize,
    pub rate_limit_rps: u32,
    pub rate_limit_burst: u32,
    pub better_auth_jwks_url: String,
    pub better_auth_issuer: String,
    pub better_auth_audience: String,
    pub internal_service_secret: String,
    pub realtime_ticket_secret: String,
    pub realtime_worker_url: String,
    pub realtime_publish_enabled: bool,
    pub supabase_url: Option<String>,
    pub supabase_service_role_key: Option<String>,
    pub supabase_storage_bucket: String,
    pub ai_provider: String,
    pub ai_base_url: String,
    pub ai_api_key: Option<String>,
    pub ai_chat_model: String,
    pub ai_embedding_model: String,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, anyhow::Error> {
        let app_env = env::var("APP_ENV").unwrap_or_else(|_| "development".to_string());
        let is_prod = app_env == "production";

        let database_url = env::var("DATABASE_URL").unwrap_or_else(|_| {
            "postgres://postgres:postgres@localhost:5432/stockmind".to_string()
        });

        let internal_service_secret = env::var("INTERNAL_SERVICE_SECRET").unwrap_or_else(|_| {
            if is_prod {
                String::new()
            } else {
                "dev-only-internal-hmac-secret-change-in-prod-32bytes".to_string()
            }
        });
        let realtime_ticket_secret = env::var("REALTIME_TICKET_SECRET").unwrap_or_else(|_| {
            if is_prod {
                String::new()
            } else {
                "dev-only-realtime-ticket-secret-change-in-prod-32b".to_string()
            }
        });

        if is_prod && (internal_service_secret.len() < 32 || realtime_ticket_secret.len() < 32) {
            anyhow::bail!("Production secrets INTERNAL_SERVICE_SECRET and REALTIME_TICKET_SECRET must be >= 32 chars");
        }

        let cors_raw = env::var("CORS_ALLOWED_ORIGINS")
            .unwrap_or_else(|_| "http://localhost:3000,http://localhost:5173".to_string());

        Ok(Self {
            app_env,
            host: env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
            port: env::var("PORT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8080),
            database_url,
            db_max_connections: env::var("DB_MAX_CONNECTIONS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(10),
            db_min_connections: env::var("DB_MIN_CONNECTIONS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1),
            cors_allowed_origins: cors_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            max_body_bytes: env::var("MAX_BODY_BYTES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5 * 1024 * 1024),
            rate_limit_rps: env::var("RATE_LIMIT_RPS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(60),
            rate_limit_burst: env::var("RATE_LIMIT_BURST")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(120),
            better_auth_jwks_url: env::var("BETTER_AUTH_JWKS_URL")
                .unwrap_or_else(|_| "http://localhost:8787/api/auth/jwks".to_string()),
            better_auth_issuer: env::var("BETTER_AUTH_ISSUER")
                .unwrap_or_else(|_| "http://localhost:8787".to_string()),
            better_auth_audience: env::var("BETTER_AUTH_AUDIENCE")
                .unwrap_or_else(|_| "stockmind-api".to_string()),
            internal_service_secret,
            realtime_ticket_secret,
            realtime_worker_url: env::var("REALTIME_WORKER_URL")
                .unwrap_or_else(|_| "http://localhost:8788".to_string()),
            realtime_publish_enabled: env::var("REALTIME_PUBLISH_ENABLED")
                .map(|v| v != "false")
                .unwrap_or(true),
            supabase_url: env::var("SUPABASE_URL").ok().filter(|v| !v.is_empty()),
            supabase_service_role_key: env::var("SUPABASE_SERVICE_ROLE_KEY")
                .ok()
                .filter(|v| !v.is_empty()),
            supabase_storage_bucket: env::var("SUPABASE_STORAGE_BUCKET")
                .unwrap_or_else(|_| "warehouse-documents".to_string()),
            ai_provider: env::var("AI_PROVIDER").unwrap_or_else(|_| "none".to_string()),
            ai_base_url: env::var("AI_BASE_URL")
                .unwrap_or_else(|_| "http://localhost:11434".to_string()),
            ai_api_key: env::var("AI_API_KEY").ok().filter(|v| !v.is_empty()),
            ai_chat_model: env::var("AI_CHAT_MODEL")
                .unwrap_or_else(|_| "llama3.2".to_string()),
            ai_embedding_model: env::var("AI_EMBEDDING_MODEL")
                .unwrap_or_else(|_| "nomic-embed-text".to_string()),
        })
    }
}
