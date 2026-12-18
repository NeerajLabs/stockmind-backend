use serde::{Deserialize, Serialize};
use shared::{GridCoord, Point3D};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PathfindingAlgorithm {
    Bfs,
    Dijkstra,
    AStar,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct RoutePlanRequest {
    pub algorithm: PathfindingAlgorithm,
    pub start: Point3D,
    pub destination_location_id: Uuid,
    #[serde(default)]
    pub include_trace: bool,
    #[serde(default = "default_true")]
    pub allow_diagonal: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AlgorithmTraceStep {
    pub step: usize,
    pub current: GridCoord,
    pub frontier_size: usize,
    pub explored_count: usize,
    pub newly_explored: Vec<GridCoord>,
    pub frontier_snapshot: Vec<GridCoord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RouteDestinationInfo {
    pub location_id: Uuid,
    pub location_code: String,
    pub retrieval_position: Point3D,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RouteStatus {
    Found,
    Unreachable,
    InvalidStart,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RoutePlanResponse {
    pub algorithm: PathfindingAlgorithm,
    pub status: RouteStatus,
    pub layout_version: i32,
    pub warehouse_id: Uuid,
    pub start: Point3D,
    pub destination: RouteDestinationInfo,
    pub path: Vec<Point3D>,
    pub total_distance_m: f64,
    pub path_cost: f64,
    pub explored_nodes: usize,
    pub execution_duration_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<Vec<AlgorithmTraceStep>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct MultiItemRouteRequest {
    pub algorithm: PathfindingAlgorithm,
    pub start: Point3D,
    pub destination_location_ids: Vec<Uuid>,
    #[serde(default)]
    pub return_to_start: bool,
    #[serde(default)]
    pub include_trace: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MultiRouteStatus {
    Found,
    PartialUnreachable,
    Unreachable,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MultiItemRouteResponse {
    pub algorithm: PathfindingAlgorithm,
    pub status: MultiRouteStatus,
    pub layout_version: i32,
    pub ordered_stops: Vec<RouteDestinationInfo>,
    pub segments: Vec<RoutePlanResponse>,
    pub total_distance_m: f64,
    pub total_explored_nodes: usize,
    pub total_execution_duration_ms: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct RouteBenchmarkRequest {
    pub start: Point3D,
    pub destination_location_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AlgorithmBenchmarkEntry {
    pub algorithm: PathfindingAlgorithm,
    pub status: MultiRouteStatus,
    pub total_distance_m: f64,
    pub path_cost: f64,
    pub explored_nodes: usize,
    pub execution_duration_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RouteBenchmarkResponse {
    pub warehouse_id: Uuid,
    pub layout_version: i32,
    pub results: Vec<AlgorithmBenchmarkEntry>,
}
