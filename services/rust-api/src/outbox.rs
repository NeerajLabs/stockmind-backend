use crate::auth::{sign_internal_hmac, AppState};
use shared::EventEnvelope;
use sqlx::{Postgres, Transaction};
use std::time::Duration;
use tokio::sync::watch;

/// Inserts a committed-to-be domain event inside an open PostgreSQL transaction.
pub async fn enqueue_outbox_event(
    tx: &mut Transaction<'_, Postgres>,
    envelope: &EventEnvelope,
) -> Result<(), sqlx::Error> {
    let json_val = serde_json::to_value(envelope).unwrap_or_default();
    sqlx::query(
        r#"
        INSERT INTO event_outbox (id, organization_id, warehouse_id, category, envelope_json, status)
        VALUES ($1, $2, $3, $4, $5, 'pending')
        "#,
    )
    .bind(envelope.event_id)
    .bind(envelope.organization_id)
    .bind(envelope.warehouse_id)
    .bind(envelope.category.as_str())
    .bind(json_val)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Immediately dispatches pending outbox events to the Cloudflare Durable Object realtime worker.
pub async fn dispatch_pending_outbox_batch(state: &AppState) -> Result<usize, anyhow::Error> {
    if !state.config.realtime_publish_enabled {
        return Ok(0);
    }

    let rows: Vec<(uuid::Uuid, uuid::Uuid, uuid::Uuid, serde_json::Value)> = sqlx::query_as(
        r#"
        SELECT id, organization_id, warehouse_id, envelope_json
        FROM event_outbox
        WHERE status = 'pending' AND attempts < 5
        ORDER BY created_at ASC
        LIMIT 25
        "#,
    )
    .fetch_all(&state.pool)
    .await?;

    let mut dispatched = 0usize;
    for (id, org_id, wh_id, envelope_json) in rows {
        let url = format!(
            "{}/internal/warehouses/{}/publish",
            state.config.realtime_worker_url.trim_end_matches('/'),
            wh_id
        );
        let body = serde_json::to_vec(&envelope_json)?;
        let sig = sign_internal_hmac(&state.config.internal_service_secret, &body)?;

        let res = state
            .http_client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("X-Organization-Id", org_id.to_string())
            .header("X-Internal-Signature", sig)
            .body(body)
            .send()
            .await;

        match res {
            Ok(resp) if resp.status().is_success() => {
                sqlx::query(
                    r#"UPDATE event_outbox SET status = 'published', published_at = NOW() WHERE id = $1"#,
                )
                .bind(id)
                .execute(&state.pool)
                .await?;
                dispatched += 1;
            }
            Ok(resp) => {
                let err_msg = format!("HTTP {}", resp.status());
                sqlx::query(
                    r#"UPDATE event_outbox SET attempts = attempts + 1, last_error = $2, status = CASE WHEN attempts + 1 >= 5 THEN 'failed' ELSE 'pending' END WHERE id = $1"#,
                )
                .bind(id)
                .bind(err_msg)
                .execute(&state.pool)
                .await?;
            }
            Err(e) => {
                sqlx::query(
                    r#"UPDATE event_outbox SET attempts = attempts + 1, last_error = $2, status = CASE WHEN attempts + 1 >= 5 THEN 'failed' ELSE 'pending' END WHERE id = $1"#,
                )
                .bind(id)
                .bind(e.to_string())
                .execute(&state.pool)
                .await?;
            }
        }
    }

    Ok(dispatched)
}

pub async fn run_outbox_worker(state: AppState, mut shutdown: watch::Receiver<bool>) {
    let mut interval = tokio::time::interval(Duration::from_millis(750));
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    tracing::info!("Outbox dispatcher shutting down gracefully");
                    break;
                }
            }
            _ = interval.tick() => {
                if let Err(err) = dispatch_pending_outbox_batch(&state).await {
                    tracing::debug!(error = %err, "Outbox dispatch tick skipped/errored");
                }
            }
        }
    }
}
