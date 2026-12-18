use crate::model::{
    AlgorithmBenchmarkEntry, PathfindingAlgorithm, RouteBenchmarkResponse,
};
use crate::multi::plan_multi_item_route;
use shared::Point3D;
use spatial::{StorageLocation, WarehouseGrid};
use uuid::Uuid;

pub fn run_route_benchmark(
    warehouse_id: Uuid,
    layout_version: i32,
    grid: &WarehouseGrid,
    start: Point3D,
    destinations: &[&StorageLocation],
) -> RouteBenchmarkResponse {
    let algos = [
        PathfindingAlgorithm::Bfs,
        PathfindingAlgorithm::Dijkstra,
        PathfindingAlgorithm::AStar,
    ];

    let results = algos
        .into_iter()
        .map(|alg| {
            let res = plan_multi_item_route(
                warehouse_id,
                layout_version,
                grid,
                alg,
                start,
                destinations,
                false,
                false,
            );
            let path_cost: f64 = res.segments.iter().map(|s| s.path_cost).sum();
            AlgorithmBenchmarkEntry {
                algorithm: alg,
                status: res.status,
                total_distance_m: res.total_distance_m,
                path_cost: (path_cost * 1000.0).round() / 1000.0,
                explored_nodes: res.total_explored_nodes,
                execution_duration_ms: res.total_execution_duration_ms,
            }
        })
        .collect();

    RouteBenchmarkResponse {
        warehouse_id,
        layout_version,
        results,
    }
}
