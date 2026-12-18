use crate::config::AppConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shared::{ApiError, AuthContext};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct AiQueryRequest {
    pub question: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RagSourceExcerpt {
    pub document_id: Uuid,
    pub title: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AiQueryResponse {
    pub answer: String,
    pub provider: String,
    pub verified_data: serde_json::Value,
    pub rag_sources: Vec<RagSourceExcerpt>,
    pub generated_explanation_only: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct IngestDocumentRequest {
    pub title: String,
    pub content: String,
    pub warehouse_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AiDocumentSummary {
    pub id: Uuid,
    pub title: String,
    pub chunk_count: usize,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Generates a deterministic 768-d normalized feature embedding locally when no external embedding model is configured.
/// Used solely for unstructured RAG document indexing; never used for exact stock numbers or expiry dates.
pub fn local_hash_embedding(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0f32; 768];
    for token in text.split_whitespace() {
        let mut hasher = Sha256::new();
        hasher.update(token.to_ascii_lowercase().as_bytes());
        let digest = hasher.finalize();
        let idx = (((digest[0] as usize) << 8) | (digest[1] as usize)) % 768;
        let sign = if digest[2] % 2 == 0 { 1.0 } else { -1.0 };
        vec[idx] += sign;
    }
    let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

pub fn format_pgvector(vec: &[f32]) -> String {
    let parts: Vec<String> = vec.iter().map(|v| format!("{v:.6}")).collect();
    format!("[{}]", parts.join(","))
}

pub fn chunk_text(content: &str, max_chars: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in content.lines() {
        if current.len() + line.len() + 1 > max_chars && !current.is_empty() {
            chunks.push(current.trim().to_string());
            current.clear();
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim().to_string());
    }
    if chunks.is_empty() && !content.trim().is_empty() {
        chunks.push(content.trim().to_string());
    }
    chunks
}

/// Fetches live authorized warehouse inventory, expiry, and alert facts directly from PostgreSQL.
pub async fn gather_verified_warehouse_facts(
    pool: &PgPool,
    ctx: &AuthContext,
    warehouse_id: Uuid,
) -> Result<serde_json::Value, ApiError> {
    let summary: (i64, i64, i64, i64, i64) = sqlx::query_as(
        r#"
        SELECT
            COUNT(*)::bigint AS total_batches,
            COALESCE(SUM(available_qty), 0)::bigint,
            COALESCE(SUM(reserved_qty), 0)::bigint,
            COALESCE(SUM(damaged_qty), 0)::bigint,
            COALESCE(SUM(expired_qty), 0)::bigint
        FROM inventory_batches
        WHERE organization_id = $1 AND warehouse_id = $2
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_one(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let expiring_rows: Vec<(String, String, Option<chrono::NaiveDate>, i32)> = sqlx::query_as(
        r#"
        SELECT p.sku, b.batch_number, b.expiry_date, b.available_qty
        FROM inventory_batches b
        JOIN products p ON p.id = b.product_id
        WHERE b.organization_id = $1
          AND b.warehouse_id = $2
          AND b.available_qty > 0
          AND b.expiry_date IS NOT NULL
          AND b.expiry_date <= (CURRENT_DATE + p.expiry_warning_days)
        ORDER BY b.expiry_date ASC
        LIMIT 10
        "#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let open_alerts: (i64,) = sqlx::query_as(
        r#"SELECT COUNT(*)::bigint FROM alerts WHERE organization_id = $1 AND warehouse_id = $2 AND status = 'open'"#,
    )
    .bind(ctx.organization_id)
    .bind(warehouse_id)
    .fetch_one(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let expiring_json: Vec<serde_json::Value> = expiring_rows
        .into_iter()
        .map(|(sku, batch, exp, qty)| {
            serde_json::json!({
                "sku": sku,
                "batch_number": batch,
                "expiry_date": exp,
                "available_qty": qty
            })
        })
        .collect();

    Ok(serde_json::json!({
        "warehouse_id": warehouse_id,
        "total_batches": summary.0,
        "available_units": summary.1,
        "reserved_units": summary.2,
        "damaged_units": summary.3,
        "expired_units": summary.4,
        "open_alerts": open_alerts.0,
        "expiring_soon_batches": expiring_json
    }))
}

pub async fn query_rag_sources(
    pool: &PgPool,
    ctx: &AuthContext,
    embedding_literal: &str,
) -> Result<Vec<RagSourceExcerpt>, ApiError> {
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        r#"
        SELECT d.id, d.title, LEFT(c.content, 400) AS excerpt
        FROM ai_document_chunks c
        JOIN ai_documents d ON d.id = c.document_id
        WHERE c.organization_id = $1 AND c.embedding IS NOT NULL
        ORDER BY c.embedding <=> $2::vector ASC
        LIMIT 3
        "#,
    )
    .bind(ctx.organization_id)
    .bind(embedding_literal)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;

    Ok(rows
        .into_iter()
        .map(|(document_id, title, excerpt)| RagSourceExcerpt {
            document_id,
            title,
            excerpt,
        })
        .collect())
}

pub async fn generate_ai_answer(
    config: &AppConfig,
    client: &reqwest::Client,
    question: &str,
    verified_data: &serde_json::Value,
    rag_sources: &[RagSourceExcerpt],
) -> (String, String) {
    let system_prompt = "You are StockMind Warehouse Intelligence. Never invent stock quantities or expiry dates; cite only the verified_data JSON provided. Distinguish verified facts from recommendations.";
    let context_prompt = format!(
        "Question: {question}\n\nVerified Live Database Facts:\n{}\n\nOrganizational Knowledge Excerpts:\n{}",
        serde_json::to_string_pretty(verified_data).unwrap_or_default(),
        serde_json::to_string_pretty(rag_sources).unwrap_or_default()
    );

    match config.ai_provider.as_str() {
        "ollama" => {
            let url = format!("{}/api/generate", config.ai_base_url.trim_end_matches('/'));
            let body = serde_json::json!({
                "model": config.ai_chat_model,
                "prompt": format!("{system_prompt}\n\n{context_prompt}"),
                "stream": false
            });
            if let Ok(resp) = client.post(url).json(&body).send().await {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    if let Some(txt) = json.get("response").and_then(|v| v.as_str()) {
                        return (txt.to_string(), format!("ollama:{}", config.ai_chat_model));
                    }
                }
            }
        }
        "openai_compatible" if config.ai_api_key.is_some() => {
            let url = format!("{}/v1/chat/completions", config.ai_base_url.trim_end_matches('/'));
            let body = serde_json::json!({
                "model": config.ai_chat_model,
                "messages": [
                    {"role": "system", "content": system_prompt},
                    {"role": "user", "content": context_prompt}
                ],
                "temperature": 0.1
            });
            if let Ok(resp) = client
                .post(url)
                .bearer_auth(config.ai_api_key.as_deref().unwrap_or_default())
                .json(&body)
                .send()
                .await
            {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    if let Some(txt) = json["choices"][0]["message"]["content"].as_str() {
                        return (
                            txt.to_string(),
                            format!("openai_compatible:{}", config.ai_chat_model),
                        );
                    }
                }
            }
        }
        _ => {}
    }

    // Deterministic, zero-key grounded summary using live DB facts + RAG excerpts
    let avail = verified_data["available_units"].as_i64().unwrap_or(0);
    let reserved = verified_data["reserved_units"].as_i64().unwrap_or(0);
    let open_alerts = verified_data["open_alerts"].as_i64().unwrap_or(0);
    let exp_count = verified_data["expiring_soon_batches"]
        .as_array()
        .map_or(0, |a| a.len());

    let answer = format!(
        "Verified warehouse snapshot: {avail} available units, {reserved} reserved units, {open_alerts} open alert(s), and {exp_count} expiring-soon batch(es). Question analyzed: \"{question}\".{}",
        if rag_sources.is_empty() {
            String::new()
        } else {
            format!(" Matched {} organizational knowledge document(s).", rag_sources.len())
        }
    );
    (answer, "deterministic_grounded".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deterministic_ai_fallback_works_without_api_keys() {
        let cfg = AppConfig::from_env().unwrap();
        let client = reqwest::Client::new();
        let facts = serde_json::json!({
            "available_units": 120,
            "reserved_units": 15,
            "open_alerts": 2,
            "expiring_soon_batches": [{"sku": "MED-1"}]
        });
        let (answer, provider) = generate_ai_answer(&cfg, &client, "How much stock?", &facts, &[]).await;
        assert_eq!(provider, "deterministic_grounded");
        assert!(answer.contains("120 available units"));
        assert!(answer.contains("15 reserved units"));
    }

    #[test]
    fn local_embedding_is_normalized_and_768_dim() {
        let emb = local_hash_embedding("cold storage insulin fefo sop");
        assert_eq!(emb.len(), 768);
        let norm: f32 = emb.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4);
    }
}
