use crate::algorithms::plan_single_route;
use crate::model::{
    MultiItemRouteResponse, MultiRouteStatus, PathfindingAlgorithm, RouteDestinationInfo,
    RoutePlanResponse, RouteStatus,
};
use shared::Point3D;
use spatial::{StorageLocation, WarehouseGrid};
use std::time::Instant;
use uuid::Uuid;

/// Plans a multi-stop retrieval route using nearest-neighbor ordering followed by 2-opt tour improvement.
pub fn plan_multi_item_route(
    warehouse_id: Uuid,
    layout_version: i32,
    grid: &WarehouseGrid,
    algorithm: PathfindingAlgorithm,
    start_point: Point3D,
    destinations: &[&StorageLocation],
    return_to_start: bool,
    include_trace: bool,
) -> MultiItemRouteResponse {
    let started = Instant::now();

    if destinations.is_empty() {
        return MultiItemRouteResponse {
            algorithm,
            status: MultiRouteStatus::Found,
            layout_version,
            ordered_stops: vec![],
            segments: vec![],
            total_distance_m: 0.0,
            total_explored_nodes: 0,
            total_execution_duration_ms: 0.0,
        };
    }

    // 1. Greedy nearest-neighbor initial order by Euclidean access_point distance
    let mut remaining: Vec<&StorageLocation> = destinations.to_vec();
    let mut ordered: Vec<&StorageLocation> = Vec::with_capacity(remaining.len());
    let mut cursor = start_point;
    while !remaining.is_empty() {
        let mut best_idx = 0;
        let mut best_dist = f64::MAX;
        for (i, loc) in remaining.iter().enumerate() {
            let d = cursor.distance_2d(&loc.access_point);
            if d < best_dist {
                best_dist = d;
                best_idx = i;
            }
        }
        let chosen = remaining.remove(best_idx);
        cursor = chosen.access_point;
        ordered.push(chosen);
    }

    // 2. Local 2-opt refinement on stop order
    if ordered.len() >= 4 {
        let mut improved = true;
        while improved {
            improved = false;
            for i in 0..ordered.len() - 1 {
                for j in (i + 2)..ordered.len() {
                    let prev_a = if i == 0 { start_point } else { ordered[i - 1].access_point };
                    let a = ordered[i].access_point;
                    let b = ordered[i + 1].access_point;
                    let c = ordered[j].access_point;
                    let next_c = if j + 1 < ordered.len() {
                        Some(ordered[j + 1].access_point)
                    } else if return_to_start {
                        Some(start_point)
                    } else {
                        None
                    };

                    let current_cost = prev_a.distance_2d(&a)
                        + next_c.map_or(0.0, |nc| c.distance_2d(&nc));
                    let swapped_cost = prev_a.distance_2d(&c)
                        + next_c.map_or(0.0, |nc| a.distance_2d(&nc));

                    // Compare endpoint transitions when reversing [i..=j]
                    let _ = b;
                    if swapped_cost + 1e-6 < current_cost {
                        ordered[i..=j].reverse();
                        improved = true;
                    }
                }
            }
        }
    }

    // 3. Compute exact grid-path segments between consecutive stops
    let mut segments: Vec<RoutePlanResponse> = Vec::new();
    let mut ordered_stops: Vec<RouteDestinationInfo> = Vec::new();
    let mut curr_pos = start_point;
    let mut found_count = 0usize;
    let mut total_dist = 0.0;
    let mut total_explored = 0usize;

    for loc in ordered {
        let seg = plan_single_route(
            warehouse_id,
            layout_version,
            grid,
            algorithm,
            curr_pos,
            loc,
            include_trace,
            true,
        );
        total_explored += seg.explored_nodes;
        if seg.status == RouteStatus::Found {
            found_count += 1;
            total_dist += seg.total_distance_m;
            curr_pos = seg.destination.retrieval_position;
            ordered_stops.push(seg.destination.clone());
        } else {
            ordered_stops.push(RouteDestinationInfo {
                location_id: loc.id,
                location_code: loc.code.clone(),
                retrieval_position: loc.access_point,
            });
        }
        segments.push(seg);
    }

    if return_to_start && found_count > 0 {
        let home = StorageLocation {
            id: Uuid::nil(),
            code: "START".to_string(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: start_point,
            dimensions: shared::Dimensions3D {
                width_m: 1.0,
                height_m: 1.0,
                depth_m: 1.0,
            },
            access_point: start_point,
            capacity_units: 1,
            occupied_units: 0,
            max_weight_kg: None,
            is_restricted: false,
        };
        let seg = plan_single_route(
            warehouse_id,
            layout_version,
            grid,
            algorithm,
            curr_pos,
            &home,
            include_trace,
            true,
        );
        total_explored += seg.explored_nodes;
        if seg.status == RouteStatus::Found {
            total_dist += seg.total_distance_m;
        }
        segments.push(seg);
    }

    let status = if found_count == destinations.len() {
        MultiRouteStatus::Found
    } else if found_count == 0 {
        MultiRouteStatus::Unreachable
    } else {
        MultiRouteStatus::PartialUnreachable
    };

    MultiItemRouteResponse {
        algorithm,
        status,
        layout_version,
        ordered_stops,
        segments,
        total_distance_m: (total_dist * 1000.0).round() / 1000.0,
        total_explored_nodes: total_explored,
        total_execution_duration_ms: started.elapsed().as_secs_f64() * 1000.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::benchmark::run_route_benchmark;
    use shared::Dimensions3D;

    #[test]
    fn multi_item_route_and_benchmark_work_across_all_algorithms() {
        let dims = Dimensions3D {
            width_m: 20.0,
            height_m: 6.0,
            depth_m: 20.0,
        };
        let grid = WarehouseGrid::from_layout(dims, 1, 1.0, &[]).unwrap();
        let l1 = StorageLocation {
            id: Uuid::new_v4(),
            code: "L1".into(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: Point3D::new(15.5, 0.0, 15.5),
            dimensions: Dimensions3D { width_m: 1.0, height_m: 1.0, depth_m: 1.0 },
            access_point: Point3D::new(15.5, 0.0, 14.5),
            capacity_units: 50,
            occupied_units: 0,
            max_weight_kg: None,
            is_restricted: false,
        };
        let l2 = StorageLocation {
            id: Uuid::new_v4(),
            code: "L2".into(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 2,
            position: Point3D::new(4.5, 0.0, 4.5),
            dimensions: Dimensions3D { width_m: 1.0, height_m: 1.0, depth_m: 1.0 },
            access_point: Point3D::new(4.5, 0.0, 3.5),
            capacity_units: 50,
            occupied_units: 0,
            max_weight_kg: None,
            is_restricted: false,
        };
        let start = Point3D::new(1.5, 0.0, 1.5);
        let multi = plan_multi_item_route(
            Uuid::new_v4(),
            1,
            &grid,
            PathfindingAlgorithm::AStar,
            start,
            &[&l1, &l2],
            true,
            false,
        );
        assert_eq!(multi.status, MultiRouteStatus::Found);
        // Nearest neighbor visits L2 (closer to 1.5,1.5) before L1
        assert_eq!(multi.ordered_stops[0].location_code, "L2");
        assert_eq!(multi.segments.len(), 3);

        let bench = run_route_benchmark(Uuid::new_v4(), 1, &grid, start, &[&l1, &l2]);
        assert_eq!(bench.results.len(), 3);
    }
}
