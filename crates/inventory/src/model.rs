use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use shared::ApiError;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Category {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct CreateCategoryRequest {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Supplier {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub name: String,
    pub contact_email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct CreateSupplierRequest {
    pub name: String,
    pub contact_email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Product {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub sku: String,
    pub barcode: Option<String>,
    pub name: String,
    pub category_id: Option<Uuid>,
    pub supplier_id: Option<Uuid>,
    pub low_stock_threshold: i32,
    pub expiry_warning_days: i32,
    pub weight_kg: f64,
    pub volume_m3: f64,
    pub retrieval_frequency: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct CreateProductRequest {
    pub sku: String,
    pub barcode: Option<String>,
    pub name: String,
    pub category_id: Option<Uuid>,
    pub supplier_id: Option<Uuid>,
    #[serde(default = "default_threshold")]
    pub low_stock_threshold: i32,
    #[serde(default = "default_warning_days")]
    pub expiry_warning_days: i32,
    #[serde(default = "default_weight")]
    pub weight_kg: f64,
    #[serde(default = "default_volume")]
    pub volume_m3: f64,
}

fn default_threshold() -> i32 {
    10
}
fn default_warning_days() -> i32 {
    14
}
fn default_weight() -> f64 {
    1.0
}
fn default_volume() -> f64 {
    0.05
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct InventoryBatch {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub warehouse_id: Uuid,
    pub product_id: Uuid,
    pub location_id: Option<Uuid>,
    pub batch_number: String,
    pub manufacturing_date: Option<NaiveDate>,
    pub expiry_date: Option<NaiveDate>,
    pub available_qty: i32,
    pub reserved_qty: i32,
    pub damaged_qty: i32,
    pub expired_qty: i32,
}

impl InventoryBatch {
    /// Applies a validated quantity transition while guaranteeing non-negative invariants.
    pub fn apply_adjustment(&mut self, adj_type: AdjustmentType, delta: i32) -> Result<(), ApiError> {
        match adj_type {
            AdjustmentType::Restock | AdjustmentType::Correction => {
                let next = self.available_qty + delta;
                if next < 0 {
                    return Err(ApiError::Conflict(format!(
                        "Insufficient available stock for batch {}: available {}, requested delta {}",
                        self.id, self.available_qty, delta
                    )));
                }
                self.available_qty = next;
            }
            AdjustmentType::Pick => {
                let amt = delta.abs();
                if self.available_qty < amt {
                    return Err(ApiError::Conflict(format!(
                        "Insufficient available stock to pick {}: available {}, requested {}",
                        self.id, self.available_qty, amt
                    )));
                }
                self.available_qty -= amt;
            }
            AdjustmentType::Damage => {
                let amt = delta.abs();
                if self.available_qty < amt {
                    return Err(ApiError::Conflict(format!(
                        "Cannot mark {} units damaged; only {} available",
                        amt, self.available_qty
                    )));
                }
                self.available_qty -= amt;
                self.damaged_qty += amt;
            }
            AdjustmentType::Expire => {
                let amt = delta.abs();
                if self.available_qty < amt {
                    return Err(ApiError::Conflict(format!(
                        "Cannot mark {} units expired; only {} available",
                        amt, self.available_qty
                    )));
                }
                self.available_qty -= amt;
                self.expired_qty += amt;
            }
        }
        Ok(())
    }

    pub fn reserve(&mut self, qty: i32) -> Result<(), ApiError> {
        if qty <= 0 {
            return Err(ApiError::Validation("Reservation quantity must be positive".to_string()));
        }
        if self.available_qty < qty {
            return Err(ApiError::Conflict(format!(
                "Insufficient available stock for batch {}: requested {} units, available {} units.",
                self.id, qty, self.available_qty
            )));
        }
        self.available_qty -= qty;
        self.reserved_qty += qty;
        Ok(())
    }

    pub fn release_reservation(&mut self, qty: i32) -> Result<(), ApiError> {
        if qty <= 0 || self.reserved_qty < qty {
            return Err(ApiError::Conflict(format!(
                "Cannot release {} reserved units from batch {} (reserved: {})",
                qty, self.id, self.reserved_qty
            )));
        }
        self.reserved_qty -= qty;
        self.available_qty += qty;
        Ok(())
    }

    pub fn consume_reservation(&mut self, qty: i32) -> Result<(), ApiError> {
        if qty <= 0 || self.reserved_qty < qty {
            return Err(ApiError::Conflict(format!(
                "Cannot consume {} reserved units from batch {} (reserved: {})",
                qty, self.id, self.reserved_qty
            )));
        }
        self.reserved_qty -= qty;
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct CreateBatchRequest {
    pub product_id: Uuid,
    pub location_id: Option<Uuid>,
    pub batch_number: String,
    pub manufacturing_date: Option<NaiveDate>,
    pub expiry_date: Option<NaiveDate>,
    pub initial_qty: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdjustmentType {
    Restock,
    Pick,
    Damage,
    Expire,
    Correction,
}

impl AdjustmentType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Restock => "restock",
            Self::Pick => "pick",
            Self::Damage => "damage",
            Self::Expire => "expire",
            Self::Correction => "correction",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct StockAdjustmentRequest {
    pub batch_id: Uuid,
    pub adjustment_type: AdjustmentType,
    pub quantity_delta: i32,
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct StockTransferRequest {
    pub batch_id: Uuid,
    pub to_warehouse_id: Option<Uuid>,
    pub to_location_id: Uuid,
    pub quantity: i32,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StockMovement {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub warehouse_id: Uuid,
    pub batch_id: Uuid,
    pub movement_type: String,
    pub quantity_delta: i32,
    pub from_location_id: Option<Uuid>,
    pub to_location_id: Option<Uuid>,
    pub reason: Option<String>,
    pub actor_user_id: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct CreateReservationRequest {
    pub batch_id: Uuid,
    pub task_id: Option<Uuid>,
    pub quantity: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StockReservation {
    pub id: Uuid,
    pub batch_id: Uuid,
    pub task_id: Option<Uuid>,
    pub quantity: i32,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CsvImportResult {
    pub imported_rows: i64,
    pub skipped_rows: i64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct InventoryReport {
    pub warehouse_id: Uuid,
    pub total_products: i64,
    pub total_batches: i64,
    pub total_available_units: i64,
    pub total_reserved_units: i64,
    pub total_damaged_units: i64,
    pub total_expired_units: i64,
    pub expiring_soon_batches: i64,
    pub low_stock_products: i64,
}
