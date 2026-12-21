//! Tests for a buyer's debit notes against GST bills

use super::{bill_from, date, line, local};
use crate::document::error::DocumentError;
use crate::gst::purchases::debit_note::*;
use crate::gst::purchases::{GstBill, GstBillLine};
use chrono::NaiveDate;

fn bill() -> GstBill {
    bill_from(local(), vec![line(1000, 18)])
}

fn note(on: NaiveDate, lines: Vec<GstBillLine>) -> Result<GstPurchaseDebitNote, DocumentError> {
    GstPurchaseDebitNote::new(&bill(), "DN/1", on, lines)
}

#[test]
fn test_note_takes_its_parties_from_the_bill_and_stays_within_it() {
    let full = note(date(2025, 11, 15), vec![line(1000, 18)]).unwrap();
    assert_eq!(full.original.number, "S/1");
    assert_eq!(full.supplier, bill().supplier);
    assert!(matches!(
        note(date(2025, 11, 15), vec![line(1001, 18)]),
        Err(DocumentError::DebitExceedsBill { .. })
    ));
    assert!(matches!(
        note(date(2025, 11, 14), vec![line(1, 18)]),
        Err(DocumentError::NoteBeforeOriginal { .. })
    ));
}

#[test]
fn test_supplier_credit_note_needs_a_number_and_follows_the_bill() {
    let note = || note(date(2025, 11, 20), vec![line(100, 18)]).unwrap();
    let answered = note()
        .with_supplier_credit_note("CN/9", date(2025, 11, 25))
        .unwrap();
    assert_eq!(answered.supplier_credit_note.unwrap().number, "CN/9");
    assert!(matches!(
        note().with_supplier_credit_note(" ", date(2025, 11, 25)),
        Err(DocumentError::EmptyNumber)
    ));
    assert!(matches!(
        note().with_supplier_credit_note("CN/9", date(2025, 11, 14)),
        Err(DocumentError::NoteBeforeOriginal { .. })
    ));
}

#[test]
fn test_json_round_trips_and_is_checked() {
    let note = note(date(2025, 11, 20), vec![line(100, 18)])
        .unwrap()
        .with_supplier_credit_note("CN/9", date(2025, 11, 25))
        .unwrap();
    let mut json = serde_json::to_value(&note).unwrap();
    let read: GstPurchaseDebitNote = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(read, note);
    json["original"]["value"] = "100".into();
    assert!(serde_json::from_value::<GstPurchaseDebitNote>(json).is_err());
}
