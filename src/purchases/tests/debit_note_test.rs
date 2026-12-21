//! Tests for debit notes against bills

use crate::document::error::DocumentError;
use crate::document::line::LineItem;
use crate::document::tax::FlatRate;
use crate::purchases::bill::Bill;
use crate::purchases::debit_note::*;
use crate::purchases::line::PurchaseLine;
use crate::purchases::posting::PurchaseAccounts;
use crate::types::Entry;
use bigdecimal::{BigDecimal, Zero};
use chrono::NaiveDate;
use std::collections::BTreeMap;
use std::str::FromStr;

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 3, day).unwrap()
}

fn chairs(quantity: i32) -> PurchaseLine {
    LineItem::new(
        "Chair",
        BigDecimal::from(quantity),
        BigDecimal::from_str("50.33").unwrap(),
        BigDecimal::from(20),
    )
    .unwrap()
    .into()
}

fn lines() -> Vec<PurchaseLine> {
    vec![
        chairs(10),
        chairs(1).with_account("equipment"),
        chairs(2).without_tax_recovery(),
    ]
}

fn bill() -> Bill<FlatRate> {
    Bill::new("S-1", date(10), "Chairs Ltd", lines(), FlatRate::new("VAT")).unwrap()
}

fn accounts() -> PurchaseAccounts {
    PurchaseAccounts::new("ap", "purchases")
        .with_input_tax("VAT", "vat_in")
        .with_round_off("rounding")
}

#[test]
fn test_note_records_its_bill_and_takes_its_supplier_and_regime() {
    let note = DebitNote::new(&bill(), "DN-1", date(12), vec![chairs(1)]).unwrap();
    assert_eq!(note.original.number, "S-1");
    assert_eq!(note.original.date, date(10));
    assert_eq!(note.supplier, "Chairs Ltd");
    assert_eq!(note.regime, FlatRate::new("VAT"));
}

#[test]
fn test_note_may_not_predate_or_exceed_its_bill() {
    assert!(DebitNote::new(&bill(), "DN-1", date(10), lines()).is_ok());
    assert!(matches!(
        DebitNote::new(&bill(), "DN-1", date(9), lines()),
        Err(DocumentError::NoteBeforeOriginal { .. })
    ));
    assert!(matches!(
        DebitNote::new(&bill(), "DN-1", date(12), vec![chairs(14)]),
        Err(DocumentError::DebitExceedsBill { .. })
    ));
}

#[test]
fn test_a_full_return_of_a_rounded_bill_clears_every_account() {
    let rounded = BigDecimal::from(785);
    let bill = bill().with_stated_total(rounded.clone()).unwrap();
    let note = DebitNote::new(&bill, "DN-1", date(12), lines())
        .unwrap()
        .with_stated_total(rounded)
        .unwrap();

    let billed = bill.to_entries(&accounts()).unwrap();
    let returned = note.to_entries(&accounts()).unwrap();
    assert!(billed.iter().any(|e| e.account_id == "rounding"));
    let net = |entries: Vec<Entry>| {
        entries
            .into_iter()
            .fold(BTreeMap::<_, BigDecimal>::new(), |mut net, e| {
                *net.entry(e.account_id).or_default() += e.entry_type.signed(&e.amount);
                net
            })
    };
    let net = net(billed.into_iter().chain(returned).collect());
    assert_eq!(net.len(), 5);
    assert!(net.values().all(Zero::is_zero), "{net:?}");
}

#[test]
fn test_json_round_trips_and_is_checked() {
    let note = DebitNote::new(&bill(), "DN-1", date(12), vec![chairs(1)]).unwrap();
    let json = serde_json::to_value(&note).unwrap();
    let read: DebitNote<FlatRate> = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(read, note);
    for (field, value) in [
        ("number", ""),
        ("date", "2025-03-09"),
        ("stated_total", "10"),
    ] {
        let mut broken = json.clone();
        broken[field] = value.into();
        assert!(
            serde_json::from_value::<DebitNote<FlatRate>>(broken).is_err(),
            "{field}"
        );
    }
}
