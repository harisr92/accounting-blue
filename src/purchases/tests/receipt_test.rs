//! Tests for goods receipts

use crate::document::error::DocumentError;
use crate::document::line::LineItem;
use crate::document::tax::NoTax;
use crate::purchases::order::PurchaseOrder;
use crate::purchases::receipt::*;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 3, day).unwrap()
}

fn order() -> PurchaseOrder<NoTax> {
    let chairs = LineItem::new(
        "Chair",
        BigDecimal::from(10),
        BigDecimal::from(50),
        BigDecimal::from(0),
    )
    .unwrap();
    PurchaseOrder::new("PO-1", date(1), "Chairs Ltd", vec![chairs], NoTax).unwrap()
}

#[test]
fn test_receipt_takes_its_orders_number_and_only_its_lines() {
    let line = |index| vec![ReceiptLine::new(index, BigDecimal::from(1)).unwrap()];
    let receipt = GoodsReceipt::new(&order(), "GR-1", date(2), line(0)).unwrap();
    assert_eq!(receipt.order_number, "PO-1");
    assert!(matches!(
        GoodsReceipt::new(&order(), "GR-1", date(2), line(1)),
        Err(DocumentError::UnknownOrderLine { order_line: 1 })
    ));
}

#[test]
fn test_quantities_must_be_possible() {
    let line = |received, rejected| {
        ReceiptLine::new(0, BigDecimal::from(received))
            .and_then(|line| line.with_rejected(BigDecimal::from(rejected)))
    };
    assert_eq!(line(5, 5).unwrap().accepted(), BigDecimal::from(0));
    for (received, rejected) in [(0, 0), (-1, 0), (5, 6), (5, -1)] {
        assert!(matches!(
            line(received, rejected),
            Err(DocumentError::InvalidReceiptQuantity { .. })
        ));
    }
    let json = r#"{"order_line": 0, "received": "5", "rejected": "6"}"#;
    assert!(serde_json::from_str::<ReceiptLine>(json).is_err());
}

#[test]
fn test_receipt_json_needs_a_number_and_lines() {
    let json = |number: &str, lines: &str| {
        format!(
            r#"{{"number": "{number}", "date": "2025-03-02", "order_number": "PO-1", "lines": {lines}}}"#
        )
    };
    let line = r#"[{"order_line": 0, "received": "5"}]"#;
    assert!(serde_json::from_str::<GoodsReceipt>(&json("GR-1", line)).is_ok());
    assert!(serde_json::from_str::<GoodsReceipt>(&json(" ", line)).is_err());
    assert!(serde_json::from_str::<GoodsReceipt>(&json("GR-1", "[]")).is_err());
}
