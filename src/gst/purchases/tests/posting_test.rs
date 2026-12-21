//! Tests for posting GST bills and debit notes

use super::{bill_from, date, karnataka, line, local, recipient, unregistered};
use crate::document::error::DocumentError;
use crate::document::posting::PostingError;
use crate::gst::invoice::Gstin;
use crate::gst::purchases::posting::*;
use crate::gst::purchases::{
    BlockedCredit, GstBill, GstPurchaseDebitNote, ItcEligibility, PurchaseIssue,
};
use crate::purchases::posting::PurchaseAccounts;
use crate::types::Entry;
use bigdecimal::{BigDecimal, Zero};
use std::collections::BTreeMap;

fn accounts() -> PurchaseAccounts {
    let accounts = gst_purchase_accounts("ap", "cost", "cgst_in", "sgst_in", "igst_in")
        .with_round_off("rounding");
    with_gst_reverse_charge(accounts, "cgst_rc", "sgst_rc", "igst_rc")
}

/// Net debit per account
fn net(entries: impl IntoIterator<Item = Entry>) -> BTreeMap<String, BigDecimal> {
    entries.into_iter().fold(BTreeMap::new(), |mut net, e| {
        *net.entry(e.account_id).or_default() += e.entry_type.signed(&e.amount);
        net
    })
}

fn assert_posts(bill: &GstBill, expected: &[(&str, i32)]) {
    let expected: BTreeMap<_, _> = expected
        .iter()
        .map(|(account, amount)| ((*account).to_string(), BigDecimal::from(*amount)))
        .collect();
    let posted = net(bill.to_entries(&accounts()).unwrap());
    assert_eq!(posted, expected);
    assert!(posted.values().sum::<BigDecimal>().is_zero());
}

fn blocked_lunch() -> crate::gst::purchases::GstBillLine {
    line(200, 5)
        .with_account("welfare")
        .with_itc(ItcEligibility::Blocked(BlockedCredit::FoodHealthAndHire))
}

#[test]
fn test_blocked_tax_goes_to_the_lines_cost() {
    assert_posts(
        &bill_from(local(), vec![line(1000, 18), blocked_lunch()]),
        &[
            ("ap", -1390),
            ("cost", 1000),
            ("welfare", 210),
            ("cgst_in", 90),
            ("sgst_in", 90),
        ],
    );
}

#[test]
fn test_reverse_charge_tax_is_owed_and_claimed() {
    assert_posts(
        &bill_from(karnataka(), vec![line(1000, 18)]).under_reverse_charge(),
        &[
            ("ap", -1000),
            ("cost", 1000),
            ("igst_in", 180),
            ("igst_rc", -180),
        ],
    );
}

#[test]
fn test_blocked_reverse_charge_tax_is_still_owed() {
    assert_posts(
        &bill_from(unregistered(), vec![blocked_lunch()]).under_reverse_charge(),
        &[
            ("ap", -200),
            ("welfare", 210),
            ("cgst_rc", -5),
            ("sgst_rc", -5),
        ],
    );
}

#[test]
fn test_a_full_return_clears_every_account() {
    let lines = || vec![line(1000, 18), blocked_lunch()];
    for (bill, stated) in [
        (bill_from(local(), lines()), 1391),
        (bill_from(karnataka(), lines()), 1389),
        (
            bill_from(unregistered(), lines()).under_reverse_charge(),
            1201,
        ),
    ] {
        let bill = bill.with_stated_total(BigDecimal::from(stated)).unwrap();
        let note = GstPurchaseDebitNote::new(&bill, "DN/1", date(2025, 12, 1), lines())
            .unwrap()
            .with_stated_total(BigDecimal::from(stated))
            .unwrap();
        let billed = bill.to_entries(&accounts()).unwrap();
        let returned = note.to_entries(&accounts()).unwrap();
        let net = net(billed.into_iter().chain(returned));
        assert!(net.values().all(Zero::is_zero), "{net:?}");
    }
}

#[test]
fn test_a_bill_that_breaks_an_error_rule_is_not_posted() {
    let taxed = bill_from(unregistered(), vec![line(1000, 18)]);
    assert!(matches!(
        taxed.to_entries(&accounts()),
        Err(GstPurchaseError::NotCompliant(issues))
            if matches!(issues[..], [PurchaseIssue::TaxNotChargeable { line: 0, .. }])
    ));
    let mut own = bill_from(local(), vec![line(1000, 18)]);
    own.recipient = Gstin::parse("27AAPFU0939F1ZV").unwrap();
    assert_ne!(own.recipient, recipient());
    assert!(matches!(
        own.to_entries(&accounts()),
        Err(GstPurchaseError::NotCompliant(_))
    ));
}

#[test]
fn test_reverse_charge_needs_its_own_accounts() {
    let bare = gst_purchase_accounts("ap", "cost", "cgst_in", "sgst_in", "igst_in");
    let bill = bill_from(local(), vec![line(1000, 18)]).under_reverse_charge();
    assert!(matches!(
        bill.to_entries(&bare),
        Err(GstPurchaseError::Document(DocumentError::Posting(
            PostingError::NoTaxAccount { .. }
        )))
    ));
}
