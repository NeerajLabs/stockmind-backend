use crate::model::InventoryBatch;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CsvBatchRow {
    pub sku: String,
    pub product_name: String,
    pub barcode: Option<String>,
    pub batch_number: String,
    pub manufacturing_date: Option<NaiveDate>,
    pub expiry_date: Option<NaiveDate>,
    pub quantity: i32,
}

pub fn parse_inventory_csv(csv_body: &str) -> (Vec<CsvBatchRow>, Vec<String>) {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(csv_body.as_bytes());
    let mut rows = Vec::new();
    let mut errors = Vec::new();

    for (idx, result) in reader.deserialize::<CsvBatchRow>().enumerate() {
        let line_no = idx + 2;
        match result {
            Ok(row) => {
                if row.sku.is_empty() || row.batch_number.is_empty() || row.quantity < 0 {
                    errors.push(format!("Row {line_no}: invalid SKU, batch_number, or negative quantity"));
                } else {
                    rows.push(row);
                }
            }
            Err(err) => errors.push(format!("Row {line_no}: {err}")),
        }
    }
    (rows, errors)
}

pub fn export_batches_csv(batches: &[InventoryBatch]) -> Result<String, String> {
    let mut wtr = csv::Writer::from_writer(vec![]);
    wtr.write_record([
        "batch_id",
        "product_id",
        "location_id",
        "batch_number",
        "manufacturing_date",
        "expiry_date",
        "available_qty",
        "reserved_qty",
        "damaged_qty",
        "expired_qty",
    ])
    .map_err(|e| e.to_string())?;

    for b in batches {
        wtr.write_record([
            b.id.to_string(),
            b.product_id.to_string(),
            b.location_id.map(|u| u.to_string()).unwrap_or_default(),
            b.batch_number.clone(),
            b.manufacturing_date.map(|d| d.to_string()).unwrap_or_default(),
            b.expiry_date.map(|d| d.to_string()).unwrap_or_default(),
            b.available_qty.to_string(),
            b.reserved_qty.to_string(),
            b.damaged_qty.to_string(),
            b.expired_qty.to_string(),
        ])
        .map_err(|e| e.to_string())?;
    }

    let bytes = wtr.into_inner().map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn csv_import_parses_valid_and_reports_invalid_rows() {
        let csv_data = "\
sku,product_name,barcode,batch_number,manufacturing_date,expiry_date,quantity
MED-001,Insulin Vial,890123456,B-101,2026-10-01,2027-01-15,50
BAD-ROW,Broken,,B-102,,, -5
";
        let (rows, errs) = parse_inventory_csv(csv_data);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sku, "MED-001");
        assert_eq!(rows[0].quantity, 50);
        assert_eq!(errs.len(), 1);
    }

    #[test]
    fn csv_export_roundtrips_batches() {
        let b = InventoryBatch {
            id: Uuid::nil(),
            organization_id: Uuid::nil(),
            warehouse_id: Uuid::nil(),
            product_id: Uuid::nil(),
            location_id: None,
            batch_number: "B-EXP-1".into(),
            manufacturing_date: None,
            expiry_date: NaiveDate::from_ymd_opt(2027, 3, 1),
            available_qty: 42,
            reserved_qty: 3,
            damaged_qty: 0,
            expired_qty: 0,
        };
        let out = export_batches_csv(&[b]).unwrap();
        assert!(out.contains("B-EXP-1"));
        assert!(out.contains("2027-03-01"));
    }
}
