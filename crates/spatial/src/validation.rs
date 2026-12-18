use crate::grid::WarehouseGrid;
use crate::model::{
    LayoutValidationIssue, LayoutValidationResult, SpatialObject, SpatialObjectType,
    StorageLocation,
};
use shared::{Dimensions3D, GridCoord};
use std::collections::{HashSet, VecDeque};

/// Validates warehouse bounds, object geometry, solid overlaps, and storage accessibility.
pub fn validate_layout(
    warehouse_dims: Dimensions3D,
    floors_count: i32,
    cell_size_m: f64,
    objects: &[SpatialObject],
    locations: &[StorageLocation],
) -> LayoutValidationResult {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let eps = 1e-4;

    // 1. Validate dimensions, coordinates, and warehouse boundaries
    let mut seen_codes = HashSet::new();
    for obj in objects {
        if !seen_codes.insert(obj.code.clone()) {
            errors.push(LayoutValidationIssue {
                code: "DUPLICATE_OBJECT_CODE".to_string(),
                message: format!("Duplicate spatial object code '{}'", obj.code),
                object_ids: vec![obj.id],
            });
        }

        if obj.floor < 0 || obj.floor >= floors_count {
            errors.push(LayoutValidationIssue {
                code: "INVALID_FLOOR".to_string(),
                message: format!(
                    "Object '{}' floor {} is outside [0, {})",
                    obj.code, obj.floor, floors_count
                ),
                object_ids: vec![obj.id],
            });
        }

        if obj.dimensions.width_m <= 0.0
            || obj.dimensions.height_m <= 0.0
            || obj.dimensions.depth_m <= 0.0
            || !obj.position.x.is_finite()
            || !obj.position.y.is_finite()
            || !obj.position.z.is_finite()
        {
            errors.push(LayoutValidationIssue {
                code: "INVALID_GEOMETRY".to_string(),
                message: format!("Object '{}' has non-positive dimensions or invalid coordinates", obj.code),
                object_ids: vec![obj.id],
            });
            continue;
        }

        let (min_x, max_x, min_z, max_z) = obj.xz_aabb();
        if min_x < -eps
            || min_z < -eps
            || max_x > warehouse_dims.width_m + eps
            || max_z > warehouse_dims.depth_m + eps
            || obj.position.y < -eps
            || obj.position.y + obj.dimensions.height_m > warehouse_dims.height_m + eps
        {
            errors.push(LayoutValidationIssue {
                code: "OUT_OF_BOUNDS".to_string(),
                message: format!(
                    "Object '{}' ({:.2}..{:.2}m X, {:.2}..{:.2}m Z) extends outside warehouse bounds ({:.2}x{:.2}x{:.2}m)",
                    obj.code, min_x, max_x, min_z, max_z,
                    warehouse_dims.width_m, warehouse_dims.height_m, warehouse_dims.depth_m
                ),
                object_ids: vec![obj.id],
            });
        }
    }

    // 2. Detect overlapping solid objects on the same floor
    for i in 0..objects.len() {
        let a = &objects[i];
        if !a.object_type.is_solid_obstacle() {
            continue;
        }
        let (ax0, ax1, az0, az1) = a.xz_aabb();
        let ay0 = a.position.y;
        let ay1 = a.position.y + a.dimensions.height_m;

        for b in objects.iter().skip(i + 1) {
            if a.floor != b.floor || !b.object_type.is_solid_obstacle() {
                continue;
            }
            // Allow parent-child hierarchy (e.g., shelf inside rack, bin inside shelf)
            if a.parent_id == Some(b.id) || b.parent_id == Some(a.id) {
                continue;
            }
            let (bx0, bx1, bz0, bz1) = b.xz_aabb();
            let by0 = b.position.y;
            let by1 = b.position.y + b.dimensions.height_m;

            let overlap_x = ax0 + eps < bx1 && bx0 + eps < ax1;
            let overlap_z = az0 + eps < bz1 && bz0 + eps < az1;
            let overlap_y = ay0 + eps < by1 && by0 + eps < ay1;

            if overlap_x && overlap_z && overlap_y {
                errors.push(LayoutValidationIssue {
                    code: "OVERLAPPING_OBJECTS".to_string(),
                    message: format!(
                        "Solid objects '{}' ({}) and '{}' ({}) overlap on floor {}",
                        a.code,
                        a.object_type.as_str(),
                        b.code,
                        b.object_type.as_str(),
                        a.floor
                    ),
                    object_ids: vec![a.id, b.id],
                });
            }
        }
    }

    // 3. Discretize grid and check reachability of all storage locations
    match WarehouseGrid::from_layout(warehouse_dims, floors_count, cell_size_m, objects) {
        Ok(grid) => {
            let mut seeds: Vec<GridCoord> = objects
                .iter()
                .filter(|o| {
                    matches!(
                        o.object_type,
                        SpatialObjectType::Entrance | SpatialObjectType::LoadingArea
                    ) && !o.restricted
                })
                .map(|o| grid.world_to_grid(o.position))
                .filter(|c| grid.get(*c).is_traversable())
                .collect();

            if seeds.is_empty() && !locations.is_empty() {
                warnings.push(LayoutValidationIssue {
                    code: "NO_ENTRANCE_OR_LOADING_AREA".to_string(),
                    message: "Layout has no entrance or loading_area; accessibility verified against floor origin.".to_string(),
                    object_ids: vec![],
                });
                let origin = GridCoord::new(0, 0, 0);
                if grid.get(origin).is_traversable() {
                    seeds.push(origin);
                }
            }

            let reachable = compute_reachable_cells(&grid, &seeds);

            let mut seen_loc_codes = HashSet::new();
            for loc in locations {
                if !seen_loc_codes.insert(loc.code.clone()) {
                    errors.push(LayoutValidationIssue {
                        code: "DUPLICATE_LOCATION_CODE".to_string(),
                        message: format!("Duplicate storage location code '{}'", loc.code),
                        object_ids: vec![loc.id],
                    });
                }

                if loc.access_point.x < -eps
                    || loc.access_point.z < -eps
                    || loc.access_point.x > warehouse_dims.width_m + eps
                    || loc.access_point.z > warehouse_dims.depth_m + eps
                {
                    errors.push(LayoutValidationIssue {
                        code: "LOCATION_ACCESS_OUT_OF_BOUNDS".to_string(),
                        message: format!("Storage location '{}' access_point is out of bounds", loc.code),
                        object_ids: vec![loc.id],
                    });
                    continue;
                }

                let access_cell = grid.world_to_grid(loc.access_point);
                if !grid.get(access_cell).is_traversable() {
                    errors.push(LayoutValidationIssue {
                        code: "INACCESSIBLE_STORAGE_LOCATION".to_string(),
                        message: format!(
                            "Storage location '{}' access_point ({:.2}, {:.2}) falls inside a blocked or restricted cell",
                            loc.code, loc.access_point.x, loc.access_point.z
                        ),
                        object_ids: vec![loc.id],
                    });
                } else if !seeds.is_empty() && !reachable.contains(&access_cell) {
                    errors.push(LayoutValidationIssue {
                        code: "UNREACHABLE_STORAGE_LOCATION".to_string(),
                        message: format!(
                            "Storage location '{}' is enclosed and unreachable from any entrance or loading area",
                            loc.code
                        ),
                        object_ids: vec![loc.id],
                    });
                }
            }
        }
        Err(msg) => {
            errors.push(LayoutValidationIssue {
                code: "INVALID_GRID_CONFIGURATION".to_string(),
                message: msg,
                object_ids: vec![],
            });
        }
    }

    LayoutValidationResult {
        valid: errors.is_empty(),
        errors,
        warnings,
    }
}

fn compute_reachable_cells(grid: &WarehouseGrid, seeds: &[GridCoord]) -> HashSet<GridCoord> {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    for &seed in seeds {
        if grid.get(seed).is_traversable() && visited.insert(seed) {
            queue.push_back(seed);
        }
    }

    let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    while let Some(curr) = queue.pop_front() {
        for (dc, dr) in dirs {
            let next = GridCoord::new(curr.floor, curr.col + dc, curr.row + dr);
            if grid.get(next).is_traversable() && visited.insert(next) {
                queue.push_back(next);
            }
        }
    }
    visited
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{Point3D, Rotation3D};
    use uuid::Uuid;

    fn make_obj(
        code: &str,
        object_type: SpatialObjectType,
        x: f64,
        z: f64,
        w: f64,
        d: f64,
    ) -> SpatialObject {
        SpatialObject {
            id: Uuid::new_v4(),
            code: code.to_string(),
            name: code.to_string(),
            object_type,
            floor: 0,
            parent_id: None,
            position: Point3D::new(x, 0.0, z),
            dimensions: Dimensions3D {
                width_m: w,
                height_m: 3.0,
                depth_m: d,
            },
            rotation_deg: Rotation3D::default(),
            walkable: !object_type.is_solid_obstacle(),
            restricted: object_type == SpatialObjectType::RestrictedArea,
            max_weight_kg: None,
            max_volume_m3: None,
            shelves_count: None,
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn detects_overlapping_racks_and_out_of_bounds() {
        let dims = Dimensions3D {
            width_m: 20.0,
            height_m: 8.0,
            depth_m: 20.0,
        };
        let objects = vec![
            make_obj("R1", SpatialObjectType::Rack, 5.0, 5.0, 4.0, 2.0),
            make_obj("R2", SpatialObjectType::Rack, 6.0, 5.0, 4.0, 2.0),
            make_obj("R3", SpatialObjectType::Rack, 19.5, 5.0, 4.0, 2.0),
        ];

        let res = validate_layout(dims, 1, 1.0, &objects, &[]);
        assert!(!res.valid);
        assert!(res.errors.iter().any(|e| e.code == "OVERLAPPING_OBJECTS"));
        assert!(res.errors.iter().any(|e| e.code == "OUT_OF_BOUNDS"));
    }

    #[test]
    fn detects_walled_off_inaccessible_storage_location() {
        let dims = Dimensions3D {
            width_m: 12.0,
            height_m: 6.0,
            depth_m: 12.0,
        };
        // Entrance at (1,1) and wall completely sealing off x >= 6
        let objects = vec![
            make_obj("ENT", SpatialObjectType::Entrance, 1.5, 1.5, 1.0, 1.0),
            make_obj("WALL", SpatialObjectType::Obstacle, 6.0, 6.0, 1.0, 12.0),
        ];
        let loc = StorageLocation {
            id: Uuid::new_v4(),
            code: "BIN-ISOLATED".to_string(),
            rack_object_id: None,
            floor: 0,
            shelf_level: 1,
            bin_index: 1,
            position: Point3D::new(9.5, 0.0, 5.5),
            dimensions: Dimensions3D {
                width_m: 1.0,
                height_m: 1.0,
                depth_m: 1.0,
            },
            access_point: Point3D::new(9.5, 0.0, 6.5),
            capacity_units: 50,
            occupied_units: 0,
            max_weight_kg: None,
            is_restricted: false,
        };

        let res = validate_layout(dims, 1, 1.0, &objects, &[loc]);
        assert!(!res.valid);
        assert!(res
            .errors
            .iter()
            .any(|e| e.code == "UNREACHABLE_STORAGE_LOCATION"));
    }
}
