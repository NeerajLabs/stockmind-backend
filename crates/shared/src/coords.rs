use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// 3D physical coordinates in meters (right-handed Y-up: X=width/east, Y=elevation/up, Z=depth/south).
/// `position` of a spatial object represents the center of its bottom footprint on its floor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Point3D {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Point3D {
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn distance_2d(&self, other: &Self) -> f64 {
        let dx = self.x - other.x;
        let dz = self.z - other.z;
        (dx * dx + dz * dz).sqrt()
    }

    pub fn distance_3d(&self, other: &Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// 3D dimensions in meters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Dimensions3D {
    pub width_m: f64,
    pub height_m: f64,
    pub depth_m: f64,
}

impl Dimensions3D {
    pub fn volume_m3(&self) -> f64 {
        self.width_m * self.height_m * self.depth_m
    }
}

/// Euler rotation in degrees; `y` is yaw around the vertical axis (0..360).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema, Default)]
pub struct Rotation3D {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Discrete 2D/floor grid coordinates for pathfinding and spatial occupancy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
pub struct GridCoord {
    pub floor: i32,
    pub col: i32,
    pub row: i32,
}

impl GridCoord {
    pub fn new(floor: i32, col: i32, row: i32) -> Self {
        Self { floor, col, row }
    }

    pub fn to_world_center(&self, cell_size_m: f64, floor_height_m: f64) -> Point3D {
        Point3D {
            x: (self.col as f64 + 0.5) * cell_size_m,
            y: self.floor as f64 * floor_height_m,
            z: (self.row as f64 + 0.5) * cell_size_m,
        }
    }

    pub fn from_world(point: Point3D, cell_size_m: f64, floor_index: i32) -> Self {
        Self {
            floor: floor_index,
            col: (point.x / cell_size_m).floor() as i32,
            row: (point.z / cell_size_m).floor() as i32,
        }
    }
}
