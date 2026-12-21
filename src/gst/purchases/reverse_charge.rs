//! The invoice a buyer issues itself for a reverse-charge purchase from an unregistered supplier
//!
//! Under a reverse charge (Section 9(3) and 9(4) of the CGST Act) the buyer owes the tax. An
//! unregistered supplier can't issue a tax invoice, so the buyer issues one to itself (Section
//! 31(3)(f)), within [`SELF_INVOICE_DAYS`] of receiving the supply (Rule 47A).

use crate::gst::invoice::types::validate_invoice_number;
use crate::gst::invoice::InvoiceError;
use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};

/// Days from receiving a supply within which its self-invoice must be issued (Rule 47A)
pub const SELF_INVOICE_DAYS: u64 = 30;

/// A buyer's own invoice for a reverse-charge purchase
///
/// The lines, value and tax are those of the [`GstBill`](super::GstBill) it is attached to with
/// [`GstBill::with_self_invoice`](super::GstBill::with_self_invoice).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawSelfInvoice")]
pub struct SelfInvoice {
    /// Number in the buyer's own series
    pub number: String,
    /// Date of issue
    pub date: NaiveDate,
    /// Date the goods or services were received
    pub received_on: NaiveDate,
}

/// Unvalidated shape of a [`SelfInvoice`], used when deserialising
#[derive(Deserialize)]
struct RawSelfInvoice {
    number: String,
    date: NaiveDate,
    received_on: NaiveDate,
}

impl TryFrom<RawSelfInvoice> for SelfInvoice {
    type Error = InvoiceError;

    fn try_from(raw: RawSelfInvoice) -> Result<Self, Self::Error> {
        Self::new(raw.number, raw.date, raw.received_on)
    }
}

impl SelfInvoice {
    /// A self-invoice numbered `number`, issued on `date` for a supply received on `received_on`
    ///
    /// # Errors
    ///
    /// [`InvoiceError::InvalidInvoiceNumber`] if the number breaks the rule for tax invoices.
    pub fn new(
        number: impl Into<String>,
        date: NaiveDate,
        received_on: NaiveDate,
    ) -> Result<Self, InvoiceError> {
        let number = number.into();
        validate_invoice_number(&number)?;
        Ok(Self {
            number,
            date,
            received_on,
        })
    }

    /// Last day to issue it
    #[must_use]
    pub fn due_by(&self) -> NaiveDate {
        self.received_on
            .checked_add_days(Days::new(SELF_INVOICE_DAYS))
            .unwrap_or(NaiveDate::MAX)
    }

    /// Whether it was issued after [`SelfInvoice::due_by`]
    #[must_use]
    pub fn is_late(&self) -> bool {
        self.date > self.due_by()
    }
}
