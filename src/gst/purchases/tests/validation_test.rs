//! Tests for the compliance checks on GST bills and debit notes

use super::{bill_from, date, line, local, unregistered};
use crate::document::validation::Issue;
use crate::gst::invoice::{ComplianceIssue, HsnMaster, Severity};
use crate::gst::purchases::validation::*;
use crate::gst::purchases::{GstBill, GstPurchaseDebitNote, SelfInvoice};

fn issues(bill: &GstBill) -> Vec<PurchaseIssue> {
    validate_gst_bill(bill, date(2026, 1, 1), HsnMaster::global()).into_issues()
}

#[test]
fn test_a_regular_suppliers_bill_is_clean() {
    assert_eq!(issues(&bill_from(local(), vec![line(1000, 18)])), []);
}

#[test]
fn test_only_a_registered_suppliers_number_is_checked_and_only_as_a_warning() {
    let numbered = |supplier, rate| {
        let mut bill = bill_from(supplier, vec![line(1000, rate)]);
        bill.number = "Bill no. 7 of 2025".to_string();
        issues(&bill)
    };
    let registered = numbered(local(), 18);
    assert!(matches!(
        registered[..],
        [PurchaseIssue::SupplierNumber { .. }]
    ));
    assert_eq!(registered[0].severity(), Severity::Warning);
    assert_eq!(numbered(unregistered(), 0), []);
}

#[test]
fn test_self_invoice_is_asked_for_then_checked_for_its_date() {
    let bill = bill_from(unregistered(), vec![line(1000, 18)]).under_reverse_charge();
    assert_eq!(issues(&bill), [PurchaseIssue::SelfInvoiceMissing]);
    let with = |day| {
        let self_invoice = SelfInvoice::new("SI/1", day, date(2025, 11, 15)).unwrap();
        issues(&bill.clone().with_self_invoice(self_invoice))
    };
    assert_eq!(with(date(2025, 12, 15)), []);
    assert_eq!(
        with(date(2025, 12, 16)),
        [PurchaseIssue::SelfInvoiceLate {
            date: date(2025, 12, 16),
            due_by: date(2025, 12, 15)
        }]
    );
}

#[test]
fn test_reverse_charge_without_a_rate_is_flagged() {
    let issues = issues(&bill_from(local(), vec![line(1000, 0)]).under_reverse_charge());
    assert!(issues.contains(&PurchaseIssue::ReverseChargeWithoutTax));
}

#[test]
fn test_shared_document_rules_apply() {
    let bill = bill_from(local(), vec![line(1000, 18)]);
    let early = validate_gst_bill(&bill, date(2025, 11, 14), HsnMaster::global());
    assert!(matches!(
        early.issues(),
        [PurchaseIssue::Document(ComplianceIssue::FutureDate { .. })]
    ));
    let mut broken = bill;
    broken.lines[0].item.hsn_sac = "99".to_string();
    assert_eq!(
        issues(&broken),
        [PurchaseIssue::Document(ComplianceIssue::InvalidHsnSac {
            line: 0,
            code: "99".to_string()
        })]
    );
}

#[test]
fn test_debit_note_waits_for_the_suppliers_credit_note() {
    let bill = bill_from(local(), vec![line(1000, 18)]);
    let day = date(2025, 12, 1);
    let note = GstPurchaseDebitNote::new(&bill, "DN/1", day, vec![line(100, 18)]).unwrap();
    let check = |note: &GstPurchaseDebitNote| {
        validate_gst_purchase_debit_note(note, day, HsnMaster::global()).into_issues()
    };
    assert_eq!(check(&note), [PurchaseIssue::SupplierCreditNoteMissing]);
    let answered = note.with_supplier_credit_note("CN/1", day).unwrap();
    assert_eq!(check(&answered), []);
}
