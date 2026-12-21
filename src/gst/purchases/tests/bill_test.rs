//! Tests for GST bills

use super::{bill_from, date, karnataka, line, local, unregistered};
use crate::document::error::DocumentError;
use crate::document::pricing::Document;
use crate::gst::purchases::bill::*;
use crate::gst::purchases::{GstPurchaseDocument, SelfInvoice};
use crate::gst::tax::{CGST_CODE, IGST_CODE};
use bigdecimal::BigDecimal;

#[test]
fn test_tax_follows_the_suppliers_state() {
    let taxes = |bill: GstBill| {
        let breakdown = bill.tax_breakdown().unwrap();
        (breakdown.tax(CGST_CODE), breakdown.tax(IGST_CODE))
    };
    assert_eq!(
        taxes(bill_from(local(), vec![line(1000, 18)])),
        (90.into(), 0.into())
    );
    assert_eq!(
        taxes(bill_from(karnataka(), vec![line(1000, 18)])),
        (0.into(), 180.into())
    );
}

#[test]
fn test_reverse_charge_leaves_the_tax_out_of_what_the_supplier_is_owed() {
    let bill = bill_from(local(), vec![line(1000, 18)]);
    assert_eq!(bill.amount_payable().unwrap(), BigDecimal::from(1180));
    let bill = bill.under_reverse_charge();
    assert_eq!(bill.amount_payable().unwrap(), BigDecimal::from(1000));
    assert!(bill
        .clone()
        .with_stated_total(BigDecimal::from(1001))
        .is_ok());
    assert!(matches!(
        bill.with_stated_total(BigDecimal::from(1180)),
        Err(DocumentError::StatedTotalMismatch { .. })
    ));
}

#[test]
fn test_only_a_reverse_charge_on_an_unregistered_supplier_needs_a_self_invoice() {
    let needs = |supplier| {
        bill_from(supplier, vec![line(1000, 18)])
            .under_reverse_charge()
            .needs_self_invoice()
    };
    assert!(needs(unregistered()));
    assert!(!needs(local()));
    assert!(!bill_from(unregistered(), vec![line(1000, 0)]).needs_self_invoice());
}

#[test]
fn test_itc_deadline_runs_from_the_self_invoice_where_one_is_needed() {
    let self_invoice = || SelfInvoice::new("SI/1", date(2026, 4, 2), date(2026, 3, 20)).unwrap();
    let bill = |supplier| {
        bill_from(supplier, vec![line(1000, 18)])
            .under_reverse_charge()
            .with_self_invoice(self_invoice())
    };
    assert_eq!(bill(local()).itc_deadline(None), date(2026, 11, 30));
    assert_eq!(bill(unregistered()).itc_deadline(None), date(2027, 11, 30));
}

#[test]
fn test_json_round_trips_and_is_checked() {
    let bill = bill_from(unregistered(), vec![line(1000, 18)])
        .under_reverse_charge()
        .with_self_invoice(
            SelfInvoice::new("SI/1", date(2025, 11, 20), date(2025, 11, 15)).unwrap(),
        )
        .for_order("PO-1")
        .with_due_date(date(2025, 12, 1))
        .unwrap()
        .with_stated_total(BigDecimal::from(1000))
        .unwrap();
    let json = serde_json::to_value(&bill).unwrap();
    assert_eq!(
        serde_json::from_value::<GstBill>(json.clone()).unwrap(),
        bill
    );
    for (field, value) in [
        ("number", " "),
        ("due_date", "2025-11-14"),
        ("stated_total", "1180"),
        ("recipient", "27AAPFU0939F1ZA"),
    ] {
        let mut broken = json.clone();
        broken[field] = value.into();
        assert!(
            serde_json::from_value::<GstBill>(broken).is_err(),
            "{field}"
        );
    }
}
