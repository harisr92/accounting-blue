//! Unit tests for the modules in this directory

mod bill_test;
mod debit_note_test;
mod document_test;
mod itc_test;
mod posting_test;
mod reverse_charge_test;
mod validation_test;

use crate::gst::invoice::{GstLineItem, Gstin, SellerRegistration, StateCode};
use crate::gst::purchases::{GstBill, GstBillLine};
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

/// The buyer in every test, registered in Maharashtra (27)
fn recipient() -> Gstin {
    Gstin::parse("27AAPFU0939F2ZU").unwrap()
}

/// A regular supplier in Maharashtra
fn local() -> SellerRegistration {
    Gstin::parse("27AAPFU0939F1ZV").unwrap().into()
}

/// A regular supplier in Karnataka (29)
fn karnataka() -> SellerRegistration {
    Gstin::parse("29AAPFU0939F1ZR").unwrap().into()
}

fn unregistered() -> SellerRegistration {
    SellerRegistration::Unregistered {
        state: StateCode::parse("27").unwrap(),
    }
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

/// A line of IT services worth `value` at `rate`%
fn line(value: i32, rate: i32) -> GstBillLine {
    GstLineItem::new(
        "998314",
        "IT services",
        BigDecimal::from(1),
        BigDecimal::from(value),
        BigDecimal::from(rate),
    )
    .unwrap()
    .into()
}

/// A bill dated 15 November 2025
fn bill_from(supplier: SellerRegistration, lines: Vec<GstBillLine>) -> GstBill {
    GstBill::new(
        "S/1",
        date(2025, 11, 15),
        "Supplier",
        supplier,
        recipient(),
        lines,
    )
    .unwrap()
}
