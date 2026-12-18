use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use shared::{Dimensions3D, Point3D, Rotation3D};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpatialObjectType {
    Zone,
    Aisle,
    Rack,
    Shelf,
    Bin,
    Entrance,
    Exit,
    LoadingArea,
    RestrictedArea,
    WalkableSpace,
    Obstacle,
}

impl SpatialObjectType {
    pub fn is_solid_obstacle(&self) -> bool {
        matches!(
            self,
            Self::Rack | Self::Shelf | Self::Bin | Self::Obstacle | Self::RestrictedArea
        )
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Zone => "zone",
            Self::Aisle => "aisle",
            Self::Rack => "rack",
            Self::Shelf => "shelf",
            Self::Bin => "bin",
            Self::Entrance => "entrance",
            Self::Exit => "exit",
            Self::LoadingArea => "loading_area",
            Self::RestrictedArea => "restricted_area",
            Self::WalkableSpace => "walkable_space",
            Self::Obstacle => "obstacle",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SpatialObject {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub object_type: SpatialObjectType,
    pub floor: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Uuid>,
    pub position: Point3D,
    pub dimensions: Dimensions3D,
    pub rotation_deg: Rotation3D,
    pub walkable: bool,
    pub restricted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_weight_kg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_volume_m3: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shelves_count: Option<i32>,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

impl SpatialObject {
    /// Axis-aligned bounding box in XZ plane accounting for yaw (`rotation_deg.y`).
    pub fn xz_aabb(&self) -> (f64, f64, f64, f64) {
        let yaw = self.rotation_deg.y.to_radians();
        let cos_y = yaw.cos().abs();
        let sin_y = yaw.sin().abs();
        let half_w = (self.dimensions.width_m * cos_y + self.dimensions.depth_m * sin_y) / 2.0;
        let half_d = (self.dimensions.width_m * sin_y + self.dimensions.depth_m * cos_y) / 2.0;
        (
            self.position.x - half_w,
            self.position.x + half_w,
            self.position.z - half_d,
            self.position.z + half_d,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StorageLocation {
    pub id: Uuid,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rack_object_id: Option<Uuid>,
    pub floor: i32,
    pub shelf_level: i32,
    pub bin_index: i32,
    pub position: Point3D,
    pub dimensions: Dimensions3D,
    pub access_point: Point3D,
    pub capacity_units: i32,
    pub occupied_units: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_weight_kg: Option<f64>,
    pub is_restricted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GridConfiguration {
    pub cell_size_m: f64,
    pub cols: i32,
    pub rows: i32,
    pub floors: i32,
    pub floor_height_m: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LayoutValidationIssue {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub object_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, Default)]
pub struct LayoutValidationResult {
    pub valid: bool,
    pub errors: Vec<LayoutValidationIssue>,
    pub warnings: Vec<LayoutValidationIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Warehouse {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub code: String,
    pub name: String,
    pub address: Option<String>,
    pub timezone: String,
    pub width_m: f64,
    pub height_m: f64,
    pub depth_m: f64,
    pub floors_count: i32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WarehouseLayoutSummary {
    pub layout_id: Uuid,
    pub warehouse_id: Uuid,
    pub version: i32,
    pub name: String,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WarehouseLayout {
    pub layout_id: Uuid,
    pub warehouse_id: Uuid,
    pub organization_id: Uuid,
    pub version: i32,
    pub name: String,
    pub is_active: bool,
    pub dimensions: Dimensions3D,
    pub grid: GridConfiguration,
    pub objects: Vec<SpatialObject>,
    pub storage_locations: Vec<StorageLocation>,
    pub validation: LayoutValidationResult,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct CreateOrUpdateLayoutRequest {
    pub name: String,
    #[serde(default = "default_cell_size")]
    pub cell_size_m: f64,
    pub objects: Vec<SpatialObject>,
    #[serde(default)]
    pub storage_locations: Vec<StorageLocation>,
}

fn default_cell_size() -> f64 {
    1.0
}
