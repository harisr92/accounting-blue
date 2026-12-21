//! Tests for input tax credit deadlines and reversals

use super::{bill_from, date, line, local};
use crate::document::posting::PostingError;
use crate::gst::purchases::itc::*;
use crate::gst::purchases::{gst_purchase_accounts, GstBill};
use crate::purchases::posting::PurchaseAccounts;
use crate::types::EntryType;
use bigdecimal::BigDecimal;
use std::str::FromStr;

fn dec(value: &str) -> BigDecimal {
    BigDecimal::from_str(value).unwrap()
}

/// 1,000 of eligible services and 1,000 that are not, dated 15 November 2025: 2,360 owed
fn bill() -> GstBill {
    let private = line(1000, 18).with_itc(ItcEligibility::NotForBusiness);
    bill_from(local(), vec![line(1000, 18), private])
}

fn accounts() -> PurchaseAccounts {
    gst_purchase_accounts("ap", "cost", "cgst_in", "sgst_in", "igst_in")
}

#[test]
fn test_deadline_is_november_after_the_financial_year() {
    assert_eq!(itc_deadline(date(2025, 4, 1), None), date(2026, 11, 30));
    assert_eq!(itc_deadline(date(2026, 3, 31), None), date(2026, 11, 30));
    assert_eq!(itc_deadline(date(2026, 4, 1), None), date(2027, 11, 30));
}

#[test]
fn test_a_late_annual_return_does_not_extend_the_deadline() {
    let filed = |day| itc_deadline(date(2026, 1, 1), Some(day));
    assert_eq!(filed(date(2026, 10, 1)), date(2026, 10, 1));
    assert_eq!(filed(date(2026, 12, 31)), date(2026, 11, 30));
}

#[test]
fn test_reversal_is_due_only_after_180_days() {
    // 15 November 2025 + 180 days
    let last_day = date(2026, 5, 14);
    let unpaid = dec("0");
    assert_eq!(unpaid_reversal(&bill(), &unpaid, last_day).unwrap(), None);
    let reversal = unpaid_reversal(&bill(), &unpaid, date(2026, 5, 15))
        .unwrap()
        .unwrap();
    // Only the credit that was claimed
    assert_eq!(reversal.cgst, dec("90"));
    assert_eq!(reversal.sgst, dec("90"));
    assert_eq!(reversal.igst, dec("0"));
}

#[test]
fn test_reversal_is_in_proportion_to_what_is_unpaid() {
    let after = date(2026, 6, 1);
    let reversed = |settled: &str| {
        unpaid_reversal(&bill(), &dec(settled), after)
            .unwrap()
            .map(|amount| amount.total())
    };
    assert_eq!(reversed("1180"), Some(dec("90")));
    assert_eq!(reversed("2360"), None);
    assert_eq!(reversed("3000"), None);
    assert_eq!(reversed("-5"), Some(dec("180")));
}

#[test]
fn test_reverse_charge_bills_are_never_reversed_for_non_payment() {
    let bill = bill().under_reverse_charge();
    assert_eq!(
        unpaid_reversal(&bill, &dec("0"), date(2027, 1, 1)).unwrap(),
        None
    );
}

#[test]
fn test_reclaim_undoes_the_reversal() {
    let amount = ItcAmount {
        igst: dec("0"),
        cgst: dec("90"),
        sgst: dec("90"),
    };
    let sides = |entries: Vec<crate::types::Entry>| -> Vec<_> {
        entries
            .into_iter()
            .map(|e| (e.account_id, e.entry_type, e.amount))
            .collect()
    };
    use EntryType::{Credit, Debit};
    let expected = |held, tax| {
        vec![
            ("hold".to_string(), held, dec("180")),
            ("cgst_in".to_string(), tax, dec("90")),
            ("sgst_in".to_string(), tax, dec("90")),
        ]
    };
    let reversal = amount.reversal_entries(&accounts(), "hold").unwrap();
    assert_eq!(sides(reversal), expected(Debit, Credit));
    let reclaim = amount.reclaim_entries(&accounts(), "hold").unwrap();
    assert_eq!(sides(reclaim), expected(Credit, Debit));
    assert_eq!(
        ItcAmount::default().reversal_entries(&accounts(), "hold"),
        Err(PostingError::NothingToPost)
    );
}
