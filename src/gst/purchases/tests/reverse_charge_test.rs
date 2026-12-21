//! Tests for self-invoices

use super::date;
use crate::gst::invoice::InvoiceError;
use crate::gst::purchases::reverse_charge::*;

#[test]
fn test_self_invoice_is_late_from_the_31st_day() {
    let issued = |day| SelfInvoice::new("SI/1", day, date(2025, 11, 1)).unwrap();
    assert_eq!(issued(date(2025, 11, 1)).due_by(), date(2025, 12, 1));
    assert!(!issued(date(2025, 12, 1)).is_late());
    assert!(issued(date(2025, 12, 2)).is_late());
}

#[test]
fn test_self_invoice_number_follows_the_tax_invoice_rule() {
    let day = date(2025, 11, 1);
    assert!(SelfInvoice::new("SI/2025-26/00001", day, day).is_ok());
    assert!(matches!(
        SelfInvoice::new("SI/2025-26/000001", day, day),
        Err(InvoiceError::InvalidInvoiceNumber { .. })
    ));
    let json = r#"{"number": "", "date": "2025-11-01", "received_on": "2025-11-01"}"#;
    assert!(serde_json::from_str::<SelfInvoice>(json).is_err());
}
