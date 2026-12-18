use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum EventCategory {
    #[serde(rename = "inventory.updated")]
    InventoryUpdated,
    #[serde(rename = "inventory.reserved")]
    InventoryReserved,
    #[serde(rename = "inventory.released")]
    InventoryReleased,
    #[serde(rename = "layout.updated")]
    LayoutUpdated,
    #[serde(rename = "task.assigned")]
    TaskAssigned,
    #[serde(rename = "task.accepted")]
    TaskAccepted,
    #[serde(rename = "task.completed")]
    TaskCompleted,
    #[serde(rename = "expiry.detected")]
    ExpiryDetected,
    #[serde(rename = "worker.connected")]
    WorkerConnected,
    #[serde(rename = "worker.disconnected")]
    WorkerDisconnected,
    #[serde(rename = "worker.position.updated")]
    WorkerPositionUpdated,
}

impl EventCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::InventoryUpdated => "inventory.updated",
            Self::InventoryReserved => "inventory.reserved",
            Self::InventoryReleased => "inventory.released",
            Self::LayoutUpdated => "layout.updated",
            Self::TaskAssigned => "task.assigned",
            Self::TaskAccepted => "task.accepted",
            Self::TaskCompleted => "task.completed",
            Self::ExpiryDetected => "expiry.detected",
            Self::WorkerConnected => "worker.connected",
            Self::WorkerDisconnected => "worker.disconnected",
            Self::WorkerPositionUpdated => "worker.position.updated",
        }
    }
}

/// Versioned real-time and transactional outbox event envelope.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EventEnvelope {
    pub schema_version: String,
    pub event_id: Uuid,
    pub seq: Option<i64>,
    pub category: EventCategory,
    pub organization_id: Uuid,
    pub warehouse_id: Uuid,
    pub actor_user_id: Option<String>,
    pub occurred_at: DateTime<Utc>,
    pub payload: serde_json::Value,
}

impl EventEnvelope {
    pub fn new(
        category: EventCategory,
        organization_id: Uuid,
        warehouse_id: Uuid,
        actor_user_id: Option<String>,
        payload: serde_json::Value,
    ) -> Self {
        Self {
            schema_version: "1.0.0".to_string(),
            event_id: Uuid::now_v7(),
            seq: None,
            category,
            organization_id,
            warehouse_id,
            actor_user_id,
            occurred_at: Utc::now(),
            payload,
        }
    }
}
