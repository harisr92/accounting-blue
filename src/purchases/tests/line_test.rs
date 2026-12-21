//! Tests for purchase lines

use crate::document::line::LineItem;
use crate::purchases::line::*;
use bigdecimal::BigDecimal;

fn item() -> LineItem {
    LineItem::new(
        "Paper",
        BigDecimal::from(2),
        BigDecimal::from(5),
        BigDecimal::from(20),
    )
    .unwrap()
}

#[test]
fn test_a_line_item_has_the_default_account_and_recoverable_tax() {
    let line = PurchaseLine::from(item());
    assert_eq!(line.cost_account(), None);
    assert_eq!(line.order_line(), None);
    assert!(line.tax_recoverable);
}

#[test]
fn test_json_defaults_to_recoverable_tax_and_still_checks_the_item() {
    let mut json = serde_json::json!({ "item": item() });
    let line: PurchaseLine = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(line, PurchaseLine::from(item()));

    json["item"]["quantity"] = "0".into();
    assert!(serde_json::from_value::<PurchaseLine>(json).is_err());
}
