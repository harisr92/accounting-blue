//! Tests for suppliers' bills

use crate::document::discount::Discount;
use crate::document::error::DocumentError;
use crate::document::line::LineItem;
use crate::document::pricing::Document;
use crate::document::tax::FlatRate;
use crate::purchases::bill::*;
use crate::purchases::line::PurchaseLine;
use crate::purchases::posting::PurchaseAccounts;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use std::str::FromStr;

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 3, day).unwrap()
}

fn chairs(quantity: i32) -> PurchaseLine {
    LineItem::new(
        "Chair",
        BigDecimal::from(quantity),
        BigDecimal::from(50),
        BigDecimal::from(20),
    )
    .unwrap()
    .into()
}

fn bill() -> Bill<FlatRate> {
    Bill::new(
        " S-1 ",
        date(10),
        "Chairs Ltd",
        vec![chairs(10)],
        FlatRate::new("VAT"),
    )
    .unwrap()
}

#[test]
fn test_bill_needs_a_number_and_lines() {
    let vat = || FlatRate::new("VAT");
    assert_eq!(bill().number, "S-1");
    assert!(matches!(
        Bill::new(" ", date(1), "S", vec![chairs(1)], vat()),
        Err(DocumentError::EmptyNumber)
    ));
    assert!(matches!(
        Bill::new("S-1", date(1), "S", vec![], vat()),
        Err(DocumentError::NoLines)
    ));
}

#[test]
fn test_discount_comes_off_before_tax() {
    let bill = bill()
        .with_discount(Discount::Percent(BigDecimal::from(10)))
        .unwrap();
    assert_eq!(bill.tax_breakdown().unwrap().total, BigDecimal::from(540));
}

#[test]
fn test_bill_may_be_due_the_day_it_is_issued_but_not_before() {
    assert!(bill().with_due_date(date(10)).is_ok());
    assert!(matches!(
        bill().with_due_date(date(9)),
        Err(DocumentError::DueBeforeDate { .. })
    ));
}

#[test]
fn test_stated_total_is_what_is_payable() {
    assert_eq!(bill().amount_payable().unwrap(), BigDecimal::from(600));
    let stated = BigDecimal::from_str("599.50").unwrap();
    let rounded = bill().with_stated_total(stated.clone()).unwrap();
    assert_eq!(rounded.amount_payable().unwrap(), stated);
    assert!(matches!(
        bill().with_stated_total(BigDecimal::from(500)),
        Err(DocumentError::StatedTotalMismatch { .. })
    ));
}

#[test]
fn test_lines_edited_away_from_the_stated_total_are_not_posted() {
    let mut bill = bill().with_stated_total(BigDecimal::from(600)).unwrap();
    bill.lines.push(chairs(1));
    let accounts = PurchaseAccounts::new("ap", "purchases")
        .with_input_tax("VAT", "vat")
        .with_round_off("rounding");
    assert!(matches!(
        bill.to_entries(&accounts),
        Err(DocumentError::StatedTotalMismatch { .. })
    ));
}

#[test]
fn test_json_round_trips_and_is_checked() {
    let bill = bill()
        .for_order("PO-1")
        .with_due_date(date(31))
        .unwrap()
        .with_stated_total(BigDecimal::from(600))
        .unwrap();
    let json = serde_json::to_value(&bill).unwrap();
    let read: Bill<FlatRate> = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(read, bill);

    for (field, value) in [
        ("number", "".into()),
        ("lines", serde_json::json!([])),
        ("due_date", "2025-03-01".into()),
        ("stated_total", "10".into()),
        ("discount", serde_json::json!({"percent": "101"})),
    ] {
        let mut broken = json.clone();
        broken[field] = value;
        assert!(
            serde_json::from_value::<Bill<FlatRate>>(broken).is_err(),
            "{field}"
        );
    }
}
