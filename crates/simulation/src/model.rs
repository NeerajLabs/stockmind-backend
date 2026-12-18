use optimization::PlacementOptimizationResponse;
use pathfinding::{AlgorithmTraceStep, PathfindingAlgorithm};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct SimulationRequest {
    pub scenario_name: String,
    pub seed: u64,
    #[serde(default = "default_cols")]
    pub grid_cols: i32,
    #[serde(default = "default_rows")]
    pub grid_rows: i32,
    #[serde(default = "default_density")]
    pub obstacle_density: f64,
    pub num_products: usize,
    pub num_tasks: usize,
    pub num_workers: usize,
    #[serde(default)]
    pub include_traces: bool,
}

fn default_cols() -> i32 {
    30
}
fn default_rows() -> i32 {
    20
}
fn default_density() -> f64 {
    0.15
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RouteComparisonMetric {
    pub algorithm: PathfindingAlgorithm,
    pub total_distance_m: f64,
    pub avg_distance_m: f64,
    pub total_explored_nodes: usize,
    pub execution_duration_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_trace: Option<Vec<AlgorithmTraceStep>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SimulationResult {
    pub run_id: Uuid,
    pub measurement_type: String,
    pub scenario_name: String,
    pub seed: u64,
    pub completed_tasks: usize,
    pub storage_utilization_pct: f64,
    pub constraint_violations: usize,
    pub estimated_efficiency_pct: f64,
    pub route_comparisons: Vec<RouteComparisonMetric>,
    pub placement_comparison: PlacementOptimizationResponse,
}
