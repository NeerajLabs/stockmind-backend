use crate::ai::{
    chunk_text, format_pgvector, gather_verified_warehouse_facts, generate_ai_answer,
    local_hash_embedding, query_rag_sources, AiDocumentSummary, AiQueryRequest, AiQueryResponse,
    IngestDocumentRequest,
};
use crate::auth::{begin_tenant_tx, require_permission, require_warehouse_access, AppState, AuthUser};
use crate::storage::StorageService;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use shared::{ApiError, Permission};
use uuid::Uuid;

#[utoipa::path(
    post,
    path = "/api/v1/warehouses/{warehouse_id}/ai/query",
    tag = "AI Intelligence",
    security(("bearerAuth" = [])),
    request_body = AiQueryRequest,
    responses((status = 200, body = AiQueryResponse))
)]
pub async fn ai_query(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Path(warehouse_id): Path<Uuid>,
    Json(req): Json<AiQueryRequest>,
) -> Result<Json<AiQueryResponse>, ApiError> {
    require_permission(&ctx, Permission::AiQuery)?;
    require_warehouse_access(&ctx, warehouse_id)?;

    if req.question.trim().len() < 2 || req.question.len() > 2000 {
        return Err(ApiError::Validation(
            "Question must be between 2 and 2000 characters".to_string(),
        ));
    }

    // 1. Always retrieve verified live DB facts (never rely on RAG for exact stock/expiry numbers)
    let verified_data = gather_verified_warehouse_facts(&state.pool, &ctx, warehouse_id).await?;

    // 2. Query pgvector RAG over organization-scoped documents
    let q_emb = local_hash_embedding(&req.question);
    let q_vec = format_pgvector(&q_emb);
    let rag_sources = query_rag_sources(&state.pool, &ctx, &q_vec).await?;

    // 3. Synthesize explanation via configured provider or deterministic fallback
    let (answer, provider) = generate_ai_answer(
        &state.config,
        &state.http_client,
        &req.question,
        &verified_data,
        &rag_sources,
    )
    .await;

    Ok(Json(AiQueryResponse {
        answer,
        provider,
        verified_data,
        rag_sources,
        generated_explanation_only: true,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/ai/documents",
    tag = "AI Intelligence",
    security(("bearerAuth" = [])),
    request_body = IngestDocumentRequest,
    responses((status = 201, body = AiDocumentSummary))
)]
pub async fn ingest_document(
    State(state): State<AppState>,
    AuthUser(ctx): AuthUser,
    Json(req): Json<IngestDocumentRequest>,
) -> Result<(StatusCode, Json<AiDocumentSummary>), ApiError> {
    require_permission(&ctx, Permission::AiDocumentManage)?;
    if let Some(wh_id) = req.warehouse_id {
        require_warehouse_access(&ctx, wh_id)?;
    }
    if req.title.trim().is_empty() || req.content.trim().is_empty() {
        return Err(ApiError::Validation(
            "Document title and content are required".to_string(),
        ));
    }

    let doc_id = Uuid::now_v7();
    let storage = StorageService::new(&state.config, state.http_client.clone());
    let storage_path = storage
        .upload_document(
            ctx.organization_id,
            &format!("rag/{doc_id}.txt"),
            "text/plain",
            req.content.as_bytes().to_vec(),
        )
        .await?;

    let chunks = chunk_text(&req.content, 800);
    let now = Utc::now();
    let mut tx = begin_tenant_tx(&state.pool, &ctx).await?;

    sqlx::query(
        r#"INSERT INTO ai_documents (id, organization_id, warehouse_id, title, storage_path, created_by, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7)"#,
    )
    .bind(doc_id)
    .bind(ctx.organization_id)
    .bind(req.warehouse_id)
    .bind(req.title.trim())
    .bind(&storage_path)
    .bind(&ctx.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;

    for (idx, chunk) in chunks.iter().enumerate() {
        let emb = format_pgvector(&local_hash_embedding(chunk));
        sqlx::query(
            r#"INSERT INTO ai_document_chunks (id, document_id, organization_id, chunk_index, content, embedding) VALUES ($1,$2,$3,$4,$5,$6::vector)"#,
        )
        .bind(Uuid::now_v7())
        .bind(doc_id)
        .bind(ctx.organization_id)
        .bind(idx as i32)
        .bind(chunk)
        .bind(emb)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }

    tx.commit().await.map_err(anyhow::Error::from)?;

    Ok((
        StatusCode::CREATED,
        Json(AiDocumentSummary {
            id: doc_id,
            title: req.title.trim().to_string(),
            chunk_count: chunks.len(),
            created_at: now,
        }),
    ))
}
