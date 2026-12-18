use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// RFC 9457 Problem Details error payload returned by all API endpoints.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProblemDetails {
    /// URI reference identifying the problem type.
    #[serde(rename = "type")]
    pub problem_type: String,
    /// Short, human-readable summary of the problem type.
    pub title: String,
    /// HTTP status code.
    pub status: u16,
    /// Human-readable explanation specific to this occurrence.
    pub detail: String,
    /// URI reference identifying the specific occurrence (usually request path).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Machine-readable application error code (e.g. `INSUFFICIENT_STOCK`).
    pub code: String,
    /// Correlation ID for log tracing (`X-Request-Id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Optional field-level validation errors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<FieldViolation>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FieldViolation {
    pub field: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("Unauthorized: {0}")]
    Unauthorized(String),

    #[error("Forbidden: {0}")]
    Forbidden(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Conflict: {0}")]
    Conflict(String),

    #[error("Validation failed: {0}")]
    Validation(String),

    #[error("Unprocessable entity: {0}")]
    Unprocessable(String),

    #[error("Payload too large: {0}")]
    PayloadTooLarge(String),

    #[error("Rate limit exceeded: {0}")]
    TooManyRequests(String),

    #[error("Bad gateway / upstream error: {0}")]
    Upstream(String),

    #[error("Internal error")]
    Internal(#[from] anyhow::Error),
}

impl ApiError {
    pub fn problem_details(&self, instance: Option<String>, request_id: Option<String>) -> (StatusCode, ProblemDetails) {
        let (status, problem_type, title, code, detail) = match self {
            Self::Unauthorized(msg) => (
                StatusCode::UNAUTHORIZED,
                "https://stockmind.dev/errors/unauthorized",
                "Unauthorized",
                "UNAUTHORIZED",
                msg.clone(),
            ),
            Self::Forbidden(msg) => (
                StatusCode::FORBIDDEN,
                "https://stockmind.dev/errors/forbidden",
                "Forbidden",
                "FORBIDDEN",
                msg.clone(),
            ),
            Self::NotFound(msg) => (
                StatusCode::NOT_FOUND,
                "https://stockmind.dev/errors/not-found",
                "Resource Not Found",
                "NOT_FOUND",
                msg.clone(),
            ),
            Self::Conflict(msg) => (
                StatusCode::CONFLICT,
                "https://stockmind.dev/errors/conflict",
                "Conflict",
                "CONFLICT",
                msg.clone(),
            ),
            Self::Validation(msg) => (
                StatusCode::BAD_REQUEST,
                "https://stockmind.dev/errors/validation-error",
                "Validation Error",
                "VALIDATION_ERROR",
                msg.clone(),
            ),
            Self::Unprocessable(msg) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "https://stockmind.dev/errors/unprocessable-entity",
                "Unprocessable Entity",
                "UNPROCESSABLE_ENTITY",
                msg.clone(),
            ),
            Self::PayloadTooLarge(msg) => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "https://stockmind.dev/errors/payload-too-large",
                "Payload Too Large",
                "PAYLOAD_TOO_LARGE",
                msg.clone(),
            ),
            Self::TooManyRequests(msg) => (
                StatusCode::TOO_MANY_REQUESTS,
                "https://stockmind.dev/errors/rate-limit-exceeded",
                "Too Many Requests",
                "RATE_LIMIT_EXCEEDED",
                msg.clone(),
            ),
            Self::Upstream(msg) => (
                StatusCode::BAD_GATEWAY,
                "https://stockmind.dev/errors/upstream-failure",
                "Upstream Service Error",
                "UPSTREAM_ERROR",
                msg.clone(),
            ),
            Self::Internal(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "https://stockmind.dev/errors/internal-error",
                "Internal Server Error",
                "INTERNAL_ERROR",
                "An unexpected internal error occurred. Reference the request_id when contacting support.".to_string(),
            ),
        };

        (
            status,
            ProblemDetails {
                problem_type: problem_type.to_string(),
                title: title.to_string(),
                status: status.as_u16(),
                detail,
                instance,
                code: code.to_string(),
                request_id,
                errors: None,
            },
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, body) = self.problem_details(None, None);
        let mut resp = (status, Json(body)).into_response();
        resp.headers_mut().insert(
            http::header::CONTENT_TYPE,
            http::HeaderValue::from_static("application/problem+json"),
        );
        resp
    }
}
