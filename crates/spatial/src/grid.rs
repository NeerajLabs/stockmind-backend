use crate::model::{GridConfiguration, SpatialObject, SpatialObjectType};
use shared::{Dimensions3D, GridCoord, Point3D};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    Walkable,
    Aisle,
    Blocked,
    Restricted,
}

impl CellKind {
    pub fn is_traversable(&self) -> bool {
        matches!(self, Self::Walkable | Self::Aisle)
    }

    /// Traversal weight multiplier: aisles are slightly preferred (1.0) vs general floor (1.15).
    pub fn cost_multiplier(&self) -> f64 {
        match self {
            Self::Aisle => 1.0,
            Self::Walkable => 1.15,
            Self::Blocked | Self::Restricted => f64::INFINITY,
        }
    }
}

/// Discretized 3D floor-grid representation of a warehouse layout used for accessibility checks & pathfinding.
#[derive(Debug, Clone)]
pub struct WarehouseGrid {
    pub config: GridConfiguration,
    cells: Vec<CellKind>,
}

impl WarehouseGrid {
    pub fn from_layout(
        dims: Dimensions3D,
        floors: i32,
        cell_size_m: f64,
        objects: &[SpatialObject],
    ) -> Result<Self, String> {
        if !cell_size_m.is_finite() || cell_size_m < 0.25 || cell_size_m > 5.0 {
            return Err("cell_size_m must be between 0.25 and 5.0 meters".to_string());
        }
        let cols = (dims.width_m / cell_size_m).ceil() as i32;
        let rows = (dims.depth_m / cell_size_m).ceil() as i32;
        let floors = floors.max(1);
        let total = (floors as usize) * (rows as usize) * (cols as usize);
        if total > 250_000 {
            return Err(format!(
                "Grid cell count ({total}) exceeds safety limit of 250,000 cells"
            ));
        }

        let floor_height_m = dims.height_m / (floors as f64);
        let mut grid = Self {
            config: GridConfiguration {
                cell_size_m,
                cols,
                rows,
                floors,
                floor_height_m,
            },
            cells: vec![CellKind::Walkable; total],
        };

        // Pass 1: mark preferred aisles
        for obj in objects {
            if obj.object_type == SpatialObjectType::Aisle {
                grid.rasterize_object(obj, CellKind::Aisle);
            }
        }
        // Pass 2: mark solid obstacles & restricted areas
        for obj in objects {
            if obj.restricted || obj.object_type == SpatialObjectType::RestrictedArea {
                grid.rasterize_object(obj, CellKind::Restricted);
            } else if obj.object_type.is_solid_obstacle() || !obj.walkable && obj.object_type != SpatialObjectType::Zone {
                grid.rasterize_object(obj, CellKind::Blocked);
            }
        }
        // Pass 3: ensure entrances, exits, and loading areas remain walkable unless marked restricted
        for obj in objects {
            if matches!(
                obj.object_type,
                SpatialObjectType::Entrance | SpatialObjectType::Exit | SpatialObjectType::LoadingArea
            ) && !obj.restricted
            {
                grid.rasterize_object(obj, CellKind::Aisle);
            }
        }

        Ok(grid)
    }

    fn idx(&self, coord: GridCoord) -> Option<usize> {
        if coord.floor < 0
            || coord.floor >= self.config.floors
            || coord.col < 0
            || coord.col >= self.config.cols
            || coord.row < 0
            || coord.row >= self.config.rows
        {
            return None;
        }
        Some(
            (coord.floor as usize) * (self.config.rows as usize) * (self.config.cols as usize)
                + (coord.row as usize) * (self.config.cols as usize)
                + (coord.col as usize),
        )
    }

    pub fn get(&self, coord: GridCoord) -> CellKind {
        self.idx(coord)
            .map(|i| self.cells[i])
            .unwrap_or(CellKind::Blocked)
    }

    pub fn set(&mut self, coord: GridCoord, kind: CellKind) {
        if let Some(i) = self.idx(coord) {
            self.cells[i] = kind;
        }
    }

    pub fn world_to_grid(&self, point: Point3D) -> GridCoord {
        let floor = ((point.y / self.config.floor_height_m).floor() as i32)
            .clamp(0, self.config.floors - 1);
        GridCoord {
            floor,
            col: (point.x / self.config.cell_size_m).floor() as i32,
            row: (point.z / self.config.cell_size_m).floor() as i32,
        }
    }

    pub fn grid_to_world(&self, coord: GridCoord) -> Point3D {
        coord.to_world_center(self.config.cell_size_m, self.config.floor_height_m)
    }

    fn rasterize_object(&mut self, obj: &SpatialObject, kind: CellKind) {
        let (min_x, max_x, min_z, max_z) = obj.xz_aabb();
        let eps = 1e-6;
        let min_col = (min_x / self.config.cell_size_m).floor() as i32;
        let max_col = ((max_x - eps) / self.config.cell_size_m).floor() as i32;
        let min_row = (min_z / self.config.cell_size_m).floor() as i32;
        let max_row = ((max_z - eps) / self.config.cell_size_m).floor() as i32;

        for col in min_col..=max_col {
            for row in min_row..=max_row {
                self.set(GridCoord::new(obj.floor, col, row), kind);
            }
        }
    }

    /// Finds the nearest traversable cell to a target world point on the same floor (for rack/bin retrieval).
    pub fn nearest_accessible_cell(&self, target: Point3D) -> Option<GridCoord> {
        let start = self.world_to_grid(target);
        if self.get(start).is_traversable() {
            return Some(start);
        }

        let mut best: Option<(f64, GridCoord)> = None;
        let max_radius = 6;
        for dr in -max_radius..=max_radius {
            for dc in -max_radius..=max_radius {
                let candidate = GridCoord::new(start.floor, start.col + dc, start.row + dr);
                if self.get(candidate).is_traversable() {
                    let dist = ((dc * dc + dr * dr) as f64).sqrt();
                    if best.is_none_or(|(b_dist, _)| dist < b_dist) {
                        best = Some((dist, candidate));
                    }
                }
            }
        }
        best.map(|(_, c)| c)
    }
}
