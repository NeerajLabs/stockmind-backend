use crate::config::AppConfig;
use shared::ApiError;

#[derive(Clone)]
pub struct StorageService {
    supabase_url: Option<String>,
    service_role_key: Option<String>,
    bucket: String,
    client: reqwest::Client,
}

impl StorageService {
    pub fn new(config: &AppConfig, client: reqwest::Client) -> Self {
        Self {
            supabase_url: config.supabase_url.clone(),
            service_role_key: config.supabase_service_role_key.clone(),
            bucket: config.supabase_storage_bucket.clone(),
            client,
        }
    }

    pub fn validate_upload(content_type: &str, size_bytes: usize) -> Result<(), ApiError> {
        const MAX_UPLOAD: usize = 10 * 1024 * 1024;
        if size_bytes == 0 || size_bytes > MAX_UPLOAD {
            return Err(ApiError::PayloadTooLarge(
                "Uploaded document must be between 1 byte and 10 MiB".to_string(),
            ));
        }
        let allowed = [
            "text/plain",
            "text/markdown",
            "text/csv",
            "application/pdf",
            "application/json",
            "image/png",
            "image/jpeg",
        ];
        if !allowed.iter().any(|t| content_type.starts_with(t)) {
            return Err(ApiError::Validation(format!(
                "Unsupported content type '{content_type}'"
            )));
        }
        Ok(())
    }

    /// Uploads a tenant-scoped object (`{organization_id}/{object_key}`) to Supabase Storage when configured.
    pub async fn upload_document(
        &self,
        organization_id: uuid::Uuid,
        object_key: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<String, ApiError> {
        Self::validate_upload(content_type, bytes.len())?;
        let sanitized_key = object_key.replace("..", "").trim_start_matches('/').to_string();
        let storage_path = format!("{organization_id}/{sanitized_key}");

        let (Some(base_url), Some(key)) = (&self.supabase_url, &self.service_role_key) else {
            // Local mode without Supabase credentials: return deterministic logical path
            return Ok(format!("local://{}/{}", self.bucket, storage_path));
        };

        let url = format!(
            "{}/storage/v1/object/{}/{}",
            base_url.trim_end_matches('/'),
            self.bucket,
            storage_path
        );

        let res = self
            .client
            .post(url)
            .header("Authorization", format!("Bearer {key}"))
            .header("apikey", key)
            .header("Content-Type", content_type)
            .header("x-upsert", "true")
            .body(bytes)
            .send()
            .await
            .map_err(|e| ApiError::Upstream(format!("Supabase storage request failed: {e}")))?;

        if !res.status().is_success() {
            return Err(ApiError::Upstream(format!(
                "Supabase storage returned HTTP {}",
                res.status()
            )));
        }

        Ok(storage_path)
    }
}
