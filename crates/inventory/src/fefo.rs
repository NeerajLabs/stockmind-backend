use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct FefoBatchInput {
    pub batch_id: Uuid,
    pub product_id: Uuid,
    pub sku: String,
    pub batch_number: String,
    pub location_id: Option<Uuid>,
    pub expiry_date: Option<NaiveDate>,
    pub available_qty: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FefoRecommendation {
    pub batch_id: Uuid,
    pub product_id: Uuid,
    pub sku: String,
    pub batch_number: String,
    pub location_id: Option<Uuid>,
    pub expiry_date: Option<NaiveDate>,
    pub days_until_expiry: Option<i64>,
    pub available_qty: i32,
    pub priority_rank: i32,
}

/// Orders non-expired available batches strictly by First Expired, First Out (FEFO).
/// Batches without an expiry date sort after dated batches, preserving deterministic UUID tie-breaking.
pub fn prioritize_fefo(inputs: Vec<FefoBatchInput>, today: NaiveDate) -> Vec<FefoRecommendation> {
    let mut active: Vec<FefoBatchInput> = inputs
        .into_iter()
        .filter(|b| b.available_qty > 0 && b.expiry_date.is_none_or(|d| d >= today))
        .collect();

    active.sort_by(|a, b| match (a.expiry_date, b.expiry_date) {
        (Some(da), Some(db)) => da.cmp(&db).then_with(|| a.batch_id.cmp(&b.batch_id)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.batch_id.cmp(&b.batch_id),
    });

    active
        .into_iter()
        .enumerate()
        .map(|(idx, b)| FefoRecommendation {
            batch_id: b.batch_id,
            product_id: b.product_id,
            sku: b.sku,
            batch_number: b.batch_number,
            location_id: b.location_id,
            expiry_date: b.expiry_date,
            days_until_expiry: b.expiry_date.map(|d| (d - today).num_days()),
            available_qty: b.available_qty,
            priority_rank: (idx + 1) as i32,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AdjustmentType, InventoryBatch};

    #[test]
    fn fefo_orders_earliest_unexpired_batches_first() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let prod = Uuid::new_v4();
        let recs = prioritize_fefo(
            vec![
                FefoBatchInput {
                    batch_id: Uuid::new_v4(),
                    product_id: prod,
                    sku: "SKU-1".into(),
                    batch_number: "B-LATE".into(),
                    location_id: None,
                    expiry_date: NaiveDate::from_ymd_opt(2027, 2, 1),
                    available_qty: 20,
                },
                FefoBatchInput {
                    batch_id: Uuid::new_v4(),
                    product_id: prod,
                    sku: "SKU-1".into(),
                    batch_number: "B-EXPIRED".into(),
                    location_id: None,
                    expiry_date: NaiveDate::from_ymd_opt(2026, 12, 1),
                    available_qty: 10,
                },
                FefoBatchInput {
                    batch_id: Uuid::new_v4(),
                    product_id: prod,
                    sku: "SKU-1".into(),
                    batch_number: "B-SOON".into(),
                    location_id: None,
                    expiry_date: NaiveDate::from_ymd_opt(2026, 12, 18),
                    available_qty: 15,
                },
            ],
            today,
        );
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].batch_number, "B-SOON");
        assert_eq!(recs[0].priority_rank, 1);
        assert_eq!(recs[1].batch_number, "B-LATE");
    }

    #[test]
    fn batch_prevents_negative_stock_and_double_reservation() {
        let mut batch = InventoryBatch {
            id: Uuid::new_v4(),
            organization_id: Uuid::new_v4(),
            warehouse_id: Uuid::new_v4(),
            product_id: Uuid::new_v4(),
            location_id: None,
            batch_number: "B-001".into(),
            manufacturing_date: None,
            expiry_date: None,
            available_qty: 10,
            reserved_qty: 0,
            damaged_qty: 0,
            expired_qty: 0,
        };
        assert!(batch.reserve(7).is_ok());
        assert_eq!(batch.available_qty, 3);
        assert_eq!(batch.reserved_qty, 7);
        assert!(batch.reserve(5).is_err());
        assert!(batch.apply_adjustment(AdjustmentType::Pick, 4).is_err());
        assert!(batch.release_reservation(3).is_ok());
        assert_eq!(batch.available_qty, 6);
    }
}
