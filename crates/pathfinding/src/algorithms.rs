use crate::model::{
    AlgorithmTraceStep, PathfindingAlgorithm, RouteDestinationInfo, RoutePlanResponse, RouteStatus,
};
use shared::{GridCoord, Point3D};
use spatial::{StorageLocation, WarehouseGrid};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::time::Instant;
use uuid::Uuid;

#[derive(Debug, Clone)]
struct HeapNode {
    coord: GridCoord,
    priority: f64,
    g_cost: f64,
}

impl PartialEq for HeapNode {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.coord == other.coord
    }
}

impl Eq for HeapNode {}

impl Ord for HeapNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .priority
            .partial_cmp(&self.priority)
            .unwrap_or(Ordering::Equal)
            .then_with(|| self.coord.cmp(&other.coord))
    }
}

impl PartialOrd for HeapNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn neighbors(grid: &WarehouseGrid, c: GridCoord, allow_diagonal: bool) -> Vec<(GridCoord, f64)> {
    let cardinal = [(1, 0, 1.0), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0)];
    let diagonal = [
        (1, 1, std::f64::consts::SQRT_2),
        (1, -1, std::f64::consts::SQRT_2),
        (-1, 1, std::f64::consts::SQRT_2),
        (-1, -1, std::f64::consts::SQRT_2),
    ];

    let mut out = Vec::with_capacity(if allow_diagonal { 8 } else { 4 });
    for (dc, dr, step_len) in cardinal {
        let next = GridCoord::new(c.floor, c.col + dc, c.row + dr);
        let cell = grid.get(next);
        if cell.is_traversable() {
            out.push((next, step_len * grid.config.cell_size_m * cell.cost_multiplier()));
        }
    }
    if allow_diagonal {
        for (dc, dr, step_len) in diagonal {
            let next = GridCoord::new(c.floor, c.col + dc, c.row + dr);
            // Prevent corner-cutting through solid racks or restricted areas
            let adj_a = GridCoord::new(c.floor, c.col + dc, c.row);
            let adj_b = GridCoord::new(c.floor, c.col, c.row + dr);
            let cell = grid.get(next);
            if cell.is_traversable()
                && grid.get(adj_a).is_traversable()
                && grid.get(adj_b).is_traversable()
            {
                out.push((next, step_len * grid.config.cell_size_m * cell.cost_multiplier()));
            }
        }
    }
    out
}

fn heuristic(a: GridCoord, b: GridCoord, cell_size_m: f64) -> f64 {
    let dx = (a.col - b.col).abs() as f64;
    let dz = (a.row - b.row).abs() as f64;
    (dx * dx + dz * dz).sqrt() * cell_size_m
}

pub fn plan_single_route(
    warehouse_id: Uuid,
    layout_version: i32,
    grid: &WarehouseGrid,
    algorithm: PathfindingAlgorithm,
    start_point: Point3D,
    destination: &StorageLocation,
    include_trace: bool,
    allow_diagonal: bool,
) -> RoutePlanResponse {
    let started = Instant::now();

    let start_cell = match grid.nearest_accessible_cell(start_point) {
        Some(c) if grid.world_to_grid(start_point) == c => c,
        _ => {
            return RoutePlanResponse {
                algorithm,
                status: RouteStatus::InvalidStart,
                layout_version,
                warehouse_id,
                start: start_point,
                destination: RouteDestinationInfo {
                    location_id: destination.id,
                    location_code: destination.code.clone(),
                    retrieval_position: destination.access_point,
                },
                path: vec![],
                total_distance_m: 0.0,
                path_cost: 0.0,
                explored_nodes: 0,
                execution_duration_ms: started.elapsed().as_secs_f64() * 1000.0,
                trace: if include_trace { Some(vec![]) } else { None },
            };
        }
    };

    let target_cell = match grid.nearest_accessible_cell(destination.access_point) {
        Some(c) => c,
        None => {
            return RoutePlanResponse {
                algorithm,
                status: RouteStatus::Unreachable,
                layout_version,
                warehouse_id,
                start: start_point,
                destination: RouteDestinationInfo {
                    location_id: destination.id,
                    location_code: destination.code.clone(),
                    retrieval_position: destination.access_point,
                },
                path: vec![],
                total_distance_m: 0.0,
                path_cost: 0.0,
                explored_nodes: 0,
                execution_duration_ms: started.elapsed().as_secs_f64() * 1000.0,
                trace: if include_trace { Some(vec![]) } else { None },
            };
        }
    };

    let retrieval_world = grid.grid_to_world(target_cell);
    let dest_info = RouteDestinationInfo {
        location_id: destination.id,
        location_code: destination.code.clone(),
        retrieval_position: retrieval_world,
    };

    let mut trace_steps: Vec<AlgorithmTraceStep> = Vec::new();
    let max_trace_steps = 500;

    let (found, came_from, g_costs, explored_nodes) = match algorithm {
        PathfindingAlgorithm::Bfs => {
            let mut queue = VecDeque::new();
            let mut visited = HashSet::new();
            let mut came_from: HashMap<GridCoord, GridCoord> = HashMap::new();
            let mut g_costs: HashMap<GridCoord, f64> = HashMap::new();

            queue.push_back(start_cell);
            visited.insert(start_cell);
            g_costs.insert(start_cell, 0.0);

            let mut explored = 0usize;
            let mut found = false;

            while let Some(curr) = queue.pop_front() {
                explored += 1;
                if curr == target_cell {
                    found = true;
                    if include_trace && trace_steps.len() < max_trace_steps {
                        trace_steps.push(AlgorithmTraceStep {
                            step: trace_steps.len(),
                            current: curr,
                            frontier_size: queue.len(),
                            explored_count: explored,
                            newly_explored: vec![curr],
                            frontier_snapshot: queue.iter().take(24).copied().collect(),
                        });
                    }
                    break;
                }

                let curr_g = g_costs[&curr];
                let mut newly = Vec::new();
                for (next, edge_cost) in neighbors(grid, curr, allow_diagonal) {
                    if visited.insert(next) {
                        came_from.insert(next, curr);
                        g_costs.insert(next, curr_g + edge_cost);
                        queue.push_back(next);
                        newly.push(next);
                    }
                }

                if include_trace && trace_steps.len() < max_trace_steps {
                    trace_steps.push(AlgorithmTraceStep {
                        step: trace_steps.len(),
                        current: curr,
                        frontier_size: queue.len(),
                        explored_count: explored,
                        newly_explored: newly,
                        frontier_snapshot: queue.iter().take(24).copied().collect(),
                    });
                }
            }

            (found, came_from, g_costs, explored)
        }
        PathfindingAlgorithm::Dijkstra | PathfindingAlgorithm::AStar => {
            let use_heuristic = algorithm == PathfindingAlgorithm::AStar;
            let mut heap = BinaryHeap::new();
            let mut came_from: HashMap<GridCoord, GridCoord> = HashMap::new();
            let mut g_costs: HashMap<GridCoord, f64> = HashMap::new();
            let mut closed = HashSet::new();

            g_costs.insert(start_cell, 0.0);
            let h0 = if use_heuristic {
                heuristic(start_cell, target_cell, grid.config.cell_size_m)
            } else {
                0.0
            };
            heap.push(HeapNode {
                coord: start_cell,
                priority: h0,
                g_cost: 0.0,
            });

            let mut explored = 0usize;
            let mut found = false;

            while let Some(HeapNode { coord: curr, g_cost, .. }) = heap.pop() {
                if !closed.insert(curr) {
                    continue;
                }
                explored += 1;

                if curr == target_cell {
                    found = true;
                    if include_trace && trace_steps.len() < max_trace_steps {
                        trace_steps.push(AlgorithmTraceStep {
                            step: trace_steps.len(),
                            current: curr,
                            frontier_size: heap.len(),
                            explored_count: explored,
                            newly_explored: vec![curr],
                            frontier_snapshot: heap.iter().take(24).map(|n| n.coord).collect(),
                        });
                    }
                    break;
                }

                let mut newly = Vec::new();
                for (next, edge_cost) in neighbors(grid, curr, allow_diagonal) {
                    if closed.contains(&next) {
                        continue;
                    }
                    let tentative_g = g_cost + edge_cost;
                    let is_better = g_costs
                        .get(&next)
                        .is_none_or(|&prev| tentative_g + 1e-9 < prev);
                    if is_better {
                        came_from.insert(next, curr);
                        g_costs.insert(next, tentative_g);
                        let h = if use_heuristic {
                            heuristic(next, target_cell, grid.config.cell_size_m)
                        } else {
                            0.0
                        };
                        heap.push(HeapNode {
                            coord: next,
                            priority: tentative_g + h,
                            g_cost: tentative_g,
                        });
                        newly.push(next);
                    }
                }

                if include_trace && trace_steps.len() < max_trace_steps {
                    trace_steps.push(AlgorithmTraceStep {
                        step: trace_steps.len(),
                        current: curr,
                        frontier_size: heap.len(),
                        explored_count: explored,
                        newly_explored: newly,
                        frontier_snapshot: heap.iter().take(24).map(|n| n.coord).collect(),
                    });
                }
            }

            (found, came_from, g_costs, explored)
        }
    };

    if !found {
        return RoutePlanResponse {
            algorithm,
            status: RouteStatus::Unreachable,
            layout_version,
            warehouse_id,
            start: start_point,
            destination: dest_info,
            path: vec![],
            total_distance_m: 0.0,
            path_cost: 0.0,
            explored_nodes,
            execution_duration_ms: started.elapsed().as_secs_f64() * 1000.0,
            trace: if include_trace { Some(trace_steps) } else { None },
        };
    }

    let mut coords = Vec::new();
    let mut cursor = target_cell;
    coords.push(cursor);
    while let Some(&prev) = came_from.get(&cursor) {
        coords.push(prev);
        cursor = prev;
    }
    coords.reverse();

    let path: Vec<Point3D> = coords.iter().map(|c| grid.grid_to_world(*c)).collect();
    let total_distance_m: f64 = path
        .windows(2)
        .map(|w| w[0].distance_2d(&w[1]))
        .sum();
    let path_cost = g_costs.get(&target_cell).copied().unwrap_or(total_distance_m);

    RoutePlanResponse {
        algorithm,
        status: RouteStatus::Found,
        layout_version,
        warehouse_id,
        start: start_point,
        destination: dest_info,
        path,
        total_distance_m: (total_distance_m * 1000.0).round() / 1000.0,
        path_cost: (path_cost * 1000.0).round() / 1000.0,
        explored_nodes,
        execution_duration_ms: started.elapsed().as_secs_f64() * 1000.0,
        trace: if include_trace { Some(trace_steps) } else { None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{Dimensions3D, Rotation3D};
    use spatial::{SpatialObject, SpatialObjectType};

    fn sample_grid_and_target() -> (WarehouseGrid, StorageLocation) {
        let dims = Dimensions3D {
            width_m: 20.0,
            height_m: 6.0,
            depth_m: 20.0,
        };
        let rack_id = Uuid::new_v4();
        let objects = vec![
            SpatialObject {
                id: rack_id,
                code: "R1".into(),
                name: "Rack 1".into(),
                object_type: SpatialObjectType::Rack,
                floor: 0,
                parent_id: None,
                position: Point3D::new(8.0, 0.0, 8.0),
                dimensions: Dimensions3D {
                    width_m: 2.0,
                    height_m: 3.0,
                    depth_m: 10.0,
                },
                rotation_deg: Rotation3D::default(),
                walkable: false,
                restricted: false,
                max_weight_kg: None,
                max_volume_m3: None,
                shelves_count: Some(3),
                metadata: serde_json::json!({}),
            },
            SpatialObject {
                id: Uuid::new_v4(),
                code: "HAZ".into(),
                name: "Restricted".into(),
                object_type: SpatialObjectType::RestrictedArea,
                floor: 0,
                parent_id: None,
                position: Point3D::new(13.0, 0.0, 5.0),
                dimensions: Dimensions3D {
                    width_m: 3.0,
                    height_m: 3.0,
                    depth_m: 3.0,
                },
                rotation_deg: Rotation3D::default(),
                walkable: false,
                restricted: true,
                max_weight_kg: None,
                max_volume_m3: None,
                shelves_count: None,
                metadata: serde_json::json!({}),
            },
        ];

        let grid = WarehouseGrid::from_layout(dims, 1, 1.0, &objects).unwrap();
        let loc = StorageLocation {
            id: Uuid::new_v4(),
            code: "R1-B1".into(),
            rack_object_id: Some(rack_id),
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: Point3D::new(8.0, 0.0, 8.0),
            dimensions: Dimensions3D {
                width_m: 1.0,
                height_m: 1.0,
                depth_m: 1.0,
            },
            // Adjacent to Rack 1 on the East side
            access_point: Point3D::new(9.5, 0.0, 8.5),
            capacity_units: 100,
            occupied_units: 0,
            max_weight_kg: None,
            is_restricted: false,
        };
        (grid, loc)
    }

    #[test]
    fn a_star_dijkstra_bfs_avoid_obstacles_and_find_valid_paths() {
        let (grid, loc) = sample_grid_and_target();
        let wh_id = Uuid::new_v4();
        let start = Point3D::new(1.5, 0.0, 8.5);

        let bfs = plan_single_route(wh_id, 1, &grid, PathfindingAlgorithm::Bfs, start, &loc, true, true);
        let dij = plan_single_route(wh_id, 1, &grid, PathfindingAlgorithm::Dijkstra, start, &loc, true, true);
        let ast = plan_single_route(wh_id, 1, &grid, PathfindingAlgorithm::AStar, start, &loc, true, true);

        assert_eq!(bfs.status, RouteStatus::Found);
        assert_eq!(dij.status, RouteStatus::Found);
        assert_eq!(ast.status, RouteStatus::Found);
        assert!(ast.explored_nodes <= dij.explored_nodes);
        assert!(ast.trace.as_ref().is_some_and(|t| !t.is_empty()));

        // Verify no path waypoint enters a blocked or restricted cell
        for wp in &ast.path {
            let cell = grid.world_to_grid(*wp);
            assert!(grid.get(cell).is_traversable(), "Waypoint entered blocked cell: {cell:?}");
        }
    }

    #[test]
    fn detects_unreachable_target() {
        let dims = Dimensions3D {
            width_m: 10.0,
            height_m: 5.0,
            depth_m: 10.0,
        };
        let wall = SpatialObject {
            id: Uuid::new_v4(),
            code: "WALL".into(),
            name: "Wall".into(),
            object_type: SpatialObjectType::Obstacle,
            floor: 0,
            parent_id: None,
            position: Point3D::new(5.0, 0.0, 5.0),
            dimensions: Dimensions3D {
                width_m: 1.0,
                height_m: 4.0,
                depth_m: 10.0,
            },
            rotation_deg: Rotation3D::default(),
            walkable: false,
            restricted: false,
            max_weight_kg: None,
            max_volume_m3: None,
            shelves_count: None,
            metadata: serde_json::json!({}),
        };
        let grid = WarehouseGrid::from_layout(dims, 1, 1.0, &[wall]).unwrap();
        let loc = StorageLocation {
            id: Uuid::new_v4(),
            code: "LOCKED".into(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: Point3D::new(8.5, 0.0, 5.5),
            dimensions: Dimensions3D {
                width_m: 1.0,
                height_m: 1.0,
                depth_m: 1.0,
            },
            access_point: Point3D::new(8.5, 0.0, 5.5),
            capacity_units: 10,
            occupied_units: 0,
            max_weight_kg: None,
            is_restricted: false,
        };
        let res = plan_single_route(
            Uuid::new_v4(),
            1,
            &grid,
            PathfindingAlgorithm::AStar,
            Point3D::new(1.5, 0.0, 5.5),
            &loc,
            false,
            true,
        );
        assert_eq!(res.status, RouteStatus::Unreachable);
    }
}
