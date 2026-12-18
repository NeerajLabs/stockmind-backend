use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MetricsSnapshot {
    pub uptime_seconds: u64,
    pub total_requests: u64,
    pub pathfinding_runs: u64,
    pub avg_pathfinding_ms: f64,
    pub optimization_runs: u64,
    pub outbox_pending: i64,
    pub outbox_failed: i64,
}

#[derive(Debug)]
pub struct AppMetrics {
    started_at: Instant,
    pub total_requests: AtomicU64,
    pub pathfinding_runs: AtomicU64,
    pub pathfinding_total_micros: AtomicU64,
    pub optimization_runs: AtomicU64,
}

impl Default for AppMetrics {
    fn default() -> Self {
        Self {
            started_at: Instant::now(),
            total_requests: AtomicU64::new(0),
            pathfinding_runs: AtomicU64::new(0),
            pathfinding_total_micros: AtomicU64::new(0),
            optimization_runs: AtomicU64::new(0),
        }
    }
}

impl AppMetrics {
    pub fn record_request(&self) {
        self.total_requests.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_pathfinding(&self, duration_ms: f64) {
        self.pathfinding_runs.fetch_add(1, Ordering::Relaxed);
        let micros = (duration_ms * 1000.0).max(0.0) as u64;
        self.pathfinding_total_micros
            .fetch_add(micros, Ordering::Relaxed);
    }

    pub fn record_optimization(&self) {
        self.optimization_runs.fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self, outbox_pending: i64, outbox_failed: i64) -> MetricsSnapshot {
        let runs = self.pathfinding_runs.load(Ordering::Relaxed);
        let micros = self.pathfinding_total_micros.load(Ordering::Relaxed);
        let avg_ms = if runs > 0 {
            (micros as f64) / (runs as f64) / 1000.0
        } else {
            0.0
        };
        MetricsSnapshot {
            uptime_seconds: self.started_at.elapsed().as_secs(),
            total_requests: self.total_requests.load(Ordering::Relaxed),
            pathfinding_runs: runs,
            avg_pathfinding_ms: (avg_ms * 1000.0).round() / 1000.0,
            optimization_runs: self.optimization_runs.load(Ordering::Relaxed),
            outbox_pending,
            outbox_failed,
        }
    }
}
