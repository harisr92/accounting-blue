//! Tests for purchase orders

use crate::document::discount::Discount;
use crate::document::error::DocumentError;
use crate::document::line::LineItem;
use crate::document::pricing::Document;
use crate::document::tax::FlatRate;
use crate::purchases::order::*;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 3, day).unwrap()
}

fn order(number: &str, lines: Vec<LineItem>) -> Result<PurchaseOrder<FlatRate>, DocumentError> {
    PurchaseOrder::new(number, date(1), "Chairs Ltd", lines, FlatRate::new("VAT"))
}

fn chairs() -> LineItem {
    LineItem::new(
        "Chair",
        BigDecimal::from(10),
        BigDecimal::from(50),
        BigDecimal::from(20),
    )
    .unwrap()
}

#[test]
fn test_order_needs_a_number_and_lines() {
    assert!(matches!(
        order("", vec![chairs()]),
        Err(DocumentError::EmptyNumber)
    ));
    assert!(matches!(order("PO-1", vec![]), Err(DocumentError::NoLines)));
}

#[test]
fn test_json_round_trips_and_checks_the_discount() {
    let order = order("PO-1", vec![chairs()])
        .unwrap()
        .with_discount(Discount::Amount(BigDecimal::from(100)))
        .unwrap()
        .with_expected_date(date(20));
    assert_eq!(order.tax_breakdown().unwrap().total, BigDecimal::from(480));

    let mut json = serde_json::to_value(&order).unwrap();
    let read: PurchaseOrder<FlatRate> = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(read, order);

    json["discount"] = serde_json::json!({"amount": "501"});
    assert!(serde_json::from_value::<PurchaseOrder<FlatRate>>(json).is_err());
}
