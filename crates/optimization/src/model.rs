use serde::{Deserialize, Serialize};
use shared::Dimensions3D;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OptimizationStrategy {
    Heuristic,
    GeneticAlgorithm,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct PlacementOptimizationRequest {
    #[serde(default = "default_strategy")]
    pub strategy: OptimizationStrategy,
    #[serde(default = "default_w_dist")]
    pub weight_distance: f64,
    #[serde(default = "default_w_exp")]
    pub weight_expiry_urgency: f64,
    #[serde(default = "default_w_util")]
    pub weight_utilization: f64,
    #[serde(default = "default_pop")]
    pub population_size: usize,
    #[serde(default = "default_gen")]
    pub generations: usize,
    #[serde(default = "default_seed")]
    pub seed: u64,
}

fn default_strategy() -> OptimizationStrategy {
    OptimizationStrategy::GeneticAlgorithm
}
fn default_w_dist() -> f64 {
    0.45
}
fn default_w_exp() -> f64 {
    0.35
}
fn default_w_util() -> f64 {
    0.20
}
fn default_pop() -> usize {
    40
}
fn default_gen() -> usize {
    50
}
fn default_seed() -> u64 {
    42
}

impl Default for PlacementOptimizationRequest {
    fn default() -> Self {
        Self {
            strategy: default_strategy(),
            weight_distance: default_w_dist(),
            weight_expiry_urgency: default_w_exp(),
            weight_utilization: default_w_util(),
            population_size: default_pop(),
            generations: default_gen(),
            seed: default_seed(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlacementItemInput {
    pub product_id: Uuid,
    pub sku: String,
    pub current_location_id: Option<Uuid>,
    pub retrieval_frequency: f64,
    pub days_until_expiry: Option<i64>,
    pub quantity: i32,
    pub weight_kg: f64,
    pub dimensions: Dimensions3D,
    pub requires_unrestricted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OptimizationMetrics {
    pub strategy: String,
    pub estimated_retrieval_cost: f64,
    pub storage_utilization_pct: f64,
    pub objective_score: f64,
    pub constraint_violations: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlacementRecommendation {
    pub product_id: Uuid,
    pub sku: String,
    pub current_location_id: Option<Uuid>,
    pub recommended_location_id: Uuid,
    pub recommended_location_code: String,
    pub reason: String,
    pub estimated_distance_saving_m: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlacementOptimizationResponse {
    pub run_id: Uuid,
    pub warehouse_id: Uuid,
    pub strategy: OptimizationStrategy,
    pub auto_applied: bool,
    pub confirmation_required: bool,
    pub baseline: OptimizationMetrics,
    pub optimized: OptimizationMetrics,
    pub improvement_pct: f64,
    pub execution_duration_ms: f64,
    pub recommendations: Vec<PlacementRecommendation>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct ConfirmPlacementRequest {
    pub approved_product_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConfirmPlacementResponse {
    pub run_id: Uuid,
    pub applied_count: usize,
}
