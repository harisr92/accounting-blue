//! Tests for the legs and entries of purchase documents

use crate::document::error::DocumentError;
use crate::document::posting::{Leg, PostingError};
use crate::document::tax::{TaxBreakdown, TaxComponent};
use crate::purchases::posting::*;
use crate::types::{Entry, EntryType};
use bigdecimal::BigDecimal;
use std::str::FromStr;

fn dec(value: &str) -> BigDecimal {
    BigDecimal::from_str(value).unwrap()
}

/// A line worth `value` with 20% VAT
fn line(account: Option<&str>, value: i32, tax_recoverable: bool) -> PostedLine {
    PostedLine {
        account: account.map(str::to_string),
        tax_recoverable,
        breakdown: TaxBreakdown::new(
            BigDecimal::from(value),
            vec![TaxComponent::new("VAT", BigDecimal::from(value / 5))],
        ),
    }
}

fn accounts() -> PurchaseAccounts {
    PurchaseAccounts::new("ap", "purchases")
        .with_input_tax("VAT", "vat_in")
        .with_self_assessed_tax("VAT", "vat_rc")
        .with_round_off("rounding")
}

fn posted(posting: &PurchasePosting) -> Vec<(String, EntryType, BigDecimal)> {
    let entries = purchase_entries(posting, &accounts(), Leg::side).unwrap();
    assert_balanced(&entries);
    entries
        .into_iter()
        .map(|e| (e.account_id, e.entry_type, e.amount))
        .collect()
}

fn assert_balanced(entries: &[Entry]) {
    let net: BigDecimal = entries.iter().map(|e| e.entry_type.signed(&e.amount)).sum();
    assert_eq!(net, BigDecimal::from(0));
}

fn debit(account: &str, amount: &str) -> (String, EntryType, BigDecimal) {
    (account.to_string(), EntryType::Debit, dec(amount))
}

fn credit(account: &str, amount: &str) -> (String, EntryType, BigDecimal) {
    (account.to_string(), EntryType::Credit, dec(amount))
}

#[test]
fn test_lines_on_the_same_account_share_an_entry() {
    let posting = PurchasePosting {
        lines: vec![
            line(None, 100, true),
            line(Some("equipment"), 500, true),
            line(Some("purchases"), 50, true),
        ],
        ..PurchasePosting::default()
    };
    assert_eq!(
        posted(&posting),
        [
            credit("ap", "780"),
            debit("purchases", "150"),
            debit("equipment", "500"),
            debit("vat_in", "130"),
        ]
    );
}

#[test]
fn test_unrecoverable_tax_is_part_of_the_cost() {
    let posting = PurchasePosting {
        lines: vec![line(None, 100, true), line(Some("meals"), 50, false)],
        ..PurchasePosting::default()
    };
    assert_eq!(
        posted(&posting),
        [
            credit("ap", "180"),
            debit("purchases", "100"),
            debit("meals", "60"),
            debit("vat_in", "20"),
        ]
    );
}

#[test]
fn test_round_off_takes_the_side_that_balances() {
    let rounded = |total: &str| PurchasePosting {
        lines: vec![line(None, 100, true)],
        stated_total: Some(dec(total)),
        self_assessed: false,
    };
    assert_eq!(
        posted(&rounded("120.40")).last(),
        Some(&debit("rounding", "0.40"))
    );
    assert_eq!(
        posted(&rounded("119.60")).last(),
        Some(&credit("rounding", "0.40"))
    );
    assert_eq!(posted(&rounded("120")).len(), 3);
}

#[test]
fn test_self_assessed_tax_is_owed_to_the_authority_and_not_the_supplier() {
    let posting = PurchasePosting {
        lines: vec![line(None, 100, true), line(Some("meals"), 50, false)],
        stated_total: None,
        self_assessed: true,
    };
    assert_eq!(
        posted(&posting),
        [
            credit("ap", "150"),
            debit("purchases", "100"),
            debit("meals", "60"),
            debit("vat_in", "20"),
            credit("vat_rc", "30"),
        ]
    );
}

#[test]
fn test_missing_accounts_are_refused() {
    let bare = PurchaseAccounts::new("ap", "purchases");
    let posting = PurchasePosting {
        lines: vec![line(None, 100, true)],
        ..PurchasePosting::default()
    };
    assert_eq!(
        purchase_entries(&posting, &bare, Leg::side),
        Err(PostingError::NoTaxAccount {
            code: "VAT".to_string()
        })
    );
    let rounded = PurchasePosting {
        stated_total: Some(dec("120.10")),
        ..posting
    };
    assert_eq!(
        purchase_entries(&rounded, &bare.with_input_tax("VAT", "v"), Leg::side),
        Err(PostingError::NoAccount {
            leg: "Round off".to_string()
        })
    );
    assert_eq!(
        purchase_entries(&PurchasePosting::default(), &accounts(), Leg::side),
        Err(PostingError::NothingToPost)
    );
}

#[test]
fn test_stated_total_may_be_one_unit_out_but_no_more() {
    let computed = dec("120.00");
    assert!(check_stated_total(&dec("121"), &computed).is_ok());
    assert!(check_stated_total(&dec("119"), &computed).is_ok());
    assert!(matches!(
        check_stated_total(&dec("121.01"), &computed),
        Err(DocumentError::StatedTotalMismatch { .. })
    ));
    assert!(check_stated_total(&dec("-0.10"), &dec("0.10")).is_err());
}
