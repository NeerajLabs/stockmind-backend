use crate::model::{RouteComparisonMetric, SimulationRequest, SimulationResult};
use optimization::{optimize_placement, PlacementItemInput, PlacementOptimizationRequest};
use pathfinding::{plan_single_route, PathfindingAlgorithm, RouteStatus};
use rand::prelude::*;
use rand_chacha::ChaCha8Rng;
use shared::{ApiError, Dimensions3D, Point3D, Rotation3D};
use spatial::{SpatialObject, SpatialObjectType, StorageLocation, WarehouseGrid};
use uuid::Uuid;

pub fn run_simulation(
    warehouse_id: Uuid,
    req: &SimulationRequest,
) -> Result<SimulationResult, ApiError> {
    if req.num_tasks == 0 || req.num_tasks > 1000 {
        return Err(ApiError::Validation(
            "num_tasks must be between 1 and 1000".to_string(),
        ));
    }
    if req.num_products == 0 || req.num_products > 500 {
        return Err(ApiError::Validation(
            "num_products must be between 1 and 500".to_string(),
        ));
    }
    if req.num_workers == 0 || req.num_workers > 50 {
        return Err(ApiError::Validation(
            "num_workers must be between 1 and 50".to_string(),
        ));
    }

    let cols = req.grid_cols.clamp(10, 100);
    let rows = req.grid_rows.clamp(10, 100);
    let dims = Dimensions3D {
        width_m: cols as f64,
        height_m: 8.0,
        depth_m: rows as f64,
    };

    let mut rng = ChaCha8Rng::seed_from_u64(req.seed);
    let mut objects = Vec::new();
    let mut locations = Vec::new();

    // Entrance at (1.5, 1.5)
    objects.push(SpatialObject {
        id: Uuid::new_v4(),
        code: "SIM-ENT".into(),
        name: "Simulated Entrance".into(),
        object_type: SpatialObjectType::Entrance,
        floor: 0,
        parent_id: None,
        position: Point3D::new(1.5, 0.0, 1.5),
        dimensions: Dimensions3D {
            width_m: 2.0,
            height_m: 3.0,
            depth_m: 2.0,
        },
        rotation_deg: Rotation3D::default(),
        walkable: true,
        restricted: false,
        max_weight_kg: None,
        max_volume_m3: None,
        shelves_count: None,
        metadata: serde_json::json!({}),
    });

    // Generate deterministic obstacle racks and storage bins leaving clear perimeter aisles
    let rack_count = (((cols * rows) as f64) * req.obstacle_density.clamp(0.0, 0.35) / 2.0)
        .round() as usize;
    for idx in 0..rack_count.max(4) {
        let cx = rng.random_range(3..(cols - 2)) as f64 + 0.5;
        let cz = rng.random_range(3..(rows - 2)) as f64 + 0.5;
        // Keep aisle rows clear on even Z to ensure reachability in benchmark grids
        if (cz.floor() as i32) % 2 == 0 {
            continue;
        }
        let rack_id = Uuid::new_v4();
        objects.push(SpatialObject {
            id: rack_id,
            code: format!("SIM-RACK-{idx}"),
            name: format!("Sim Rack {idx}"),
            object_type: SpatialObjectType::Rack,
            floor: 0,
            parent_id: None,
            position: Point3D::new(cx, 0.0, cz),
            dimensions: Dimensions3D {
                width_m: 1.0,
                height_m: 3.0,
                depth_m: 1.0,
            },
            rotation_deg: Rotation3D::default(),
            walkable: false,
            restricted: false,
            max_weight_kg: Some(1000.0),
            max_volume_m3: Some(3.0),
            shelves_count: Some(3),
            metadata: serde_json::json!({}),
        });

        locations.push(StorageLocation {
            id: Uuid::new_v4(),
            code: format!("LOC-{idx}"),
            rack_object_id: Some(rack_id),
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: Point3D::new(cx, 0.0, cz),
            dimensions: Dimensions3D {
                width_m: 1.0,
                height_m: 1.0,
                depth_m: 1.0,
            },
            access_point: Point3D::new(cx, 0.0, cz - 1.0),
            capacity_units: 200,
            occupied_units: 0,
            max_weight_kg: Some(500.0),
            is_restricted: false,
        });
    }

    if locations.is_empty() {
        locations.push(StorageLocation {
            id: Uuid::new_v4(),
            code: "LOC-DEFAULT".into(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: Point3D::new(5.5, 0.0, 5.5),
            dimensions: Dimensions3D {
                width_m: 1.0,
                height_m: 1.0,
                depth_m: 1.0,
            },
            access_point: Point3D::new(5.5, 0.0, 4.5),
            capacity_units: 500,
            occupied_units: 0,
            max_weight_kg: Some(500.0),
            is_restricted: false,
        });
    }

    let grid = WarehouseGrid::from_layout(dims, 1, 1.0, &objects)
        .map_err(ApiError::Unprocessable)?;

    // Synthesize worker start positions and retrieval tasks
    let worker_starts: Vec<Point3D> = (0..req.num_workers)
        .map(|w| Point3D::new(1.5, 0.0, 1.5 + ((w as f64) * 0.2).min(2.0)))
        .collect();

    let mut task_pairs = Vec::with_capacity(req.num_tasks);
    for t in 0..req.num_tasks {
        let start = worker_starts[t % worker_starts.len()];
        let target_idx = rng.random_range(0..locations.len());
        task_pairs.push((start, target_idx));
    }

    let algos = [
        PathfindingAlgorithm::Bfs,
        PathfindingAlgorithm::Dijkstra,
        PathfindingAlgorithm::AStar,
    ];

    let mut route_comparisons = Vec::with_capacity(3);
    let mut completed_tasks = 0usize;

    for (alg_idx, alg) in algos.into_iter().enumerate() {
        let mut total_dist = 0.0;
        let mut total_explored = 0usize;
        let mut total_ms = 0.0;
        let mut completed = 0usize;
        let mut sample_trace = None;

        for (task_idx, &(start, loc_idx)) in task_pairs.iter().enumerate() {
            let want_trace = req.include_traces && task_idx == 0;
            let res = plan_single_route(
                warehouse_id,
                1,
                &grid,
                alg,
                start,
                &locations[loc_idx],
                want_trace,
                true,
            );
            total_explored += res.explored_nodes;
            total_ms += res.execution_duration_ms;
            if res.status == RouteStatus::Found {
                completed += 1;
                total_dist += res.total_distance_m;
            }
            if want_trace {
                sample_trace = res.trace;
            }
        }

        if alg_idx == 2 {
            completed_tasks = completed;
        }

        route_comparisons.push(RouteComparisonMetric {
            algorithm: alg,
            total_distance_m: (total_dist * 100.0).round() / 100.0,
            avg_distance_m: if completed > 0 {
                ((total_dist / completed as f64) * 100.0).round() / 100.0
            } else {
                0.0
            },
            total_explored_nodes: total_explored,
            execution_duration_ms: (total_ms * 1000.0).round() / 1000.0,
            sample_trace,
        });
    }

    // Placement optimization comparison
    let items: Vec<PlacementItemInput> = (0..req.num_products.min(100))
        .map(|i| PlacementItemInput {
            product_id: Uuid::new_v4(),
            sku: format!("SIM-SKU-{i:03}"),
            current_location_id: Some(locations[i % locations.len()].id),
            retrieval_frequency: rng.random_range(0.5..12.0),
            days_until_expiry: Some(rng.random_range(3..120)),
            quantity: rng.random_range(5..30),
            weight_kg: 1.0,
            dimensions: Dimensions3D {
                width_m: 0.4,
                height_m: 0.4,
                depth_m: 0.4,
            },
            requires_unrestricted: true,
        })
        .collect();

    let placement_comparison = optimize_placement(
        warehouse_id,
        &items,
        &locations,
        Point3D::new(1.5, 0.0, 1.5),
        &PlacementOptimizationRequest {
            seed: req.seed,
            ..Default::default()
        },
    )?;

    let estimated_efficiency_pct = if completed_tasks > 0 {
        ((completed_tasks as f64 / req.num_tasks as f64) * 100.0 * 100.0).round() / 100.0
    } else {
        0.0
    };

    Ok(SimulationResult {
        run_id: Uuid::now_v7(),
        measurement_type: "simulated_estimate".to_string(),
        scenario_name: req.scenario_name.clone(),
        seed: req.seed,
        completed_tasks,
        storage_utilization_pct: placement_comparison.optimized.storage_utilization_pct,
        constraint_violations: placement_comparison.optimized.constraint_violations,
        estimated_efficiency_pct,
        route_comparisons,
        placement_comparison,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_seed_produces_identical_simulation_metrics() {
        let wh = Uuid::new_v4();
        let req = SimulationRequest {
            scenario_name: "Capstone Benchmark".into(),
            seed: 2026,
            grid_cols: 20,
            grid_rows: 16,
            obstacle_density: 0.15,
            num_products: 15,
            num_tasks: 20,
            num_workers: 3,
            include_traces: true,
        };
        let r1 = run_simulation(wh, &req).unwrap();
        let r2 = run_simulation(wh, &req).unwrap();
        assert_eq!(r1.measurement_type, "simulated_estimate");
        assert_eq!(r1.completed_tasks, r2.completed_tasks);
        assert_eq!(
            r1.route_comparisons[2].total_explored_nodes,
            r2.route_comparisons[2].total_explored_nodes
        );
        assert!(r1.route_comparisons[2].sample_trace.is_some());
    }
}
