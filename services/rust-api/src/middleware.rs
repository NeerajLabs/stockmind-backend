use crate::metrics::AppMetrics;
use axum::{
    extract::{Request, State},
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use shared::ProblemDetails;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;
use tower_http::cors::{AllowOrigin, CorsLayer};
use uuid::Uuid;

pub static X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Lightweight sliding-window / token-bucket per-IP rate limiter protecting API & compute routes.
#[derive(Clone)]
pub struct RateLimiter {
    buckets: Arc<Mutex<HashMap<String, (f64, Instant)>>>,
    rps: f64,
    burst: f64,
}

impl RateLimiter {
    pub fn new(rps: u32, burst: u32) -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
            rps: rps.max(1) as f64,
            burst: burst.max(1) as f64,
        }
    }

    pub async fn allow(&self, key: &str) -> bool {
        let mut map = self.buckets.lock().await;
        if map.len() > 10_000 {
            map.clear();
        }
        let now = Instant::now();
        let entry = map.entry(key.to_string()).or_insert((self.burst, now));
        let elapsed = now.duration_since(entry.1).as_secs_f64();
        entry.0 = (entry.0 + elapsed * self.rps).min(self.burst);
        entry.1 = now;
        if entry.0 >= 1.0 {
            entry.0 -= 1.0;
            true
        } else {
            false
        }
    }
}

pub async fn request_context_middleware(
    State(metrics): State<Arc<AppMetrics>>,
    mut req: Request,
    next: Next,
) -> Response {
    metrics.record_request();

    let req_id = req
        .headers()
        .get(&X_REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("req_{}", Uuid::now_v7().simple()));

    if let Ok(hv) = HeaderValue::from_str(&req_id) {
        req.headers_mut().insert(X_REQUEST_ID.clone(), hv);
    }

    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let started = Instant::now();

    let mut res = next.run(req).await;

    if let Ok(hv) = HeaderValue::from_str(&req_id) {
        res.headers_mut().insert(X_REQUEST_ID.clone(), hv);
    }

    tracing::info!(
        request_id = %req_id,
        method = %method,
        path = %path,
        status = res.status().as_u16(),
        latency_ms = started.elapsed().as_secs_f64() * 1000.0,
        "http_request"
    );

    res
}

pub async fn rate_limit_middleware(
    State(limiter): State<RateLimiter>,
    req: Request,
    next: Next,
) -> Response {
    let client_ip = req
        .headers()
        .get("cf-connecting-ip")
        .or_else(|| req.headers().get("x-forwarded-for"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("local")
        .split(',')
        .next()
        .unwrap_or("local")
        .trim()
        .to_string();

    if !limiter.allow(&client_ip).await {
        let problem = ProblemDetails {
            problem_type: "https://stockmind.dev/errors/rate-limit-exceeded".to_string(),
            title: "Too Many Requests".to_string(),
            status: StatusCode::TOO_MANY_REQUESTS.as_u16(),
            detail: "Rate limit exceeded. Retry shortly.".to_string(),
            instance: Some(req.uri().path().to_string()),
            code: "RATE_LIMIT_EXCEEDED".to_string(),
            request_id: req
                .headers()
                .get(&X_REQUEST_ID)
                .and_then(|v| v.to_str().ok())
                .map(ToString::to_string),
            errors: None,
        };
        let mut resp = (StatusCode::TOO_MANY_REQUESTS, Json(problem)).into_response();
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        return resp;
    }

    next.run(req).await
}

pub fn build_cors_layer(allowed_origins: &[String]) -> CorsLayer {
    let origins: Vec<HeaderValue> = allowed_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-organization-id"),
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static("x-request-id"),
        ])
        .expose_headers([X_REQUEST_ID.clone()])
        .allow_credentials(true)
}
