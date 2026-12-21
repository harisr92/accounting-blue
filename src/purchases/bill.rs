//! Bills received from suppliers under any tax regime
//!
//! A [`Bill`] records the invoice a supplier issued: its number, date, [`PurchaseLine`]s, an
//! optional discount and the [`TaxRegime`] its lines are taxed under. Its pricing comes from
//! [`Document`], and [`Bill::to_entries`] posts it to the ledger.

use crate::document::discount::Discount;
use crate::document::error::DocumentError;
use crate::document::posting::Leg;
use crate::document::pricing::Document;
use crate::document::tax::{TaxBreakdown, TaxError, TaxRegime};
use crate::document::validation::check_document;
use crate::purchases::line::PurchaseLine;
use crate::purchases::matching::SupplierBill;
use crate::purchases::posting::{
    check_stated_total, purchase_entries, PostedLine, PurchaseAccounts, PurchasePosting,
};
use crate::types::Entry;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// A supplier's bill taxed under the regime `R`, such as
/// [`FlatRate`](crate::document::FlatRate) for VAT
///
/// Deserialising goes through the same checks as [`Bill::new`] and the `with_*` methods.
///
/// # Example
///
/// ```
/// use accounting_core::document::{Document, FlatRate, LineItem};
/// use accounting_core::purchases::{Bill, PurchaseAccounts, PurchaseLine};
/// use bigdecimal::BigDecimal;
/// use chrono::NaiveDate;
///
/// # fn main() -> Result<(), accounting_core::Error> {
/// let item = |name, price| LineItem::new(name, BigDecimal::from(1), BigDecimal::from(price),
///     BigDecimal::from(20));
/// let bill = Bill::new("S-104", NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(), "Paper Co", vec![
///     PurchaseLine::from(item("Paper", 100)?),
///     PurchaseLine::from(item("Printer", 400)?).with_account("equipment"),
/// ], FlatRate::new("VAT"))?;
/// assert_eq!(bill.tax_breakdown()?.total, BigDecimal::from(600));
///
/// // Cr payable 600, Dr stationery 100, Dr equipment 400, Dr vat-input 100
/// let accounts = PurchaseAccounts::new("payable", "stationery").with_input_tax("VAT", "vat-input");
/// assert_eq!(bill.to_entries(&accounts)?.len(), 4);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "RawBill<R>",
    bound(deserialize = "R: TaxRegime<Error = TaxError> + Clone + Deserialize<'de>")
)]
pub struct Bill<R> {
    /// The supplier's own number for the bill
    pub number: String,
    /// Date the supplier issued it
    pub date: NaiveDate,
    /// Who is owed
    pub supplier: String,
    /// What is billed
    pub lines: Vec<PurchaseLine>,
    /// Discount off the subtotal, before tax, shared across the lines by value
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discount: Option<Discount>,
    /// Date payment is due
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_date: Option<NaiveDate>,
    /// Number of the purchase order it bills
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_number: Option<String>,
    /// Total printed on the bill, when the supplier rounds it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stated_total: Option<BigDecimal>,
    /// The regime the lines are taxed under
    pub regime: R,
}

/// Unvalidated shape of a [`Bill`], used when deserialising
#[derive(Deserialize)]
struct RawBill<R> {
    number: String,
    date: NaiveDate,
    supplier: String,
    lines: Vec<PurchaseLine>,
    #[serde(default)]
    discount: Option<Discount>,
    #[serde(default)]
    due_date: Option<NaiveDate>,
    #[serde(default)]
    order_number: Option<String>,
    #[serde(default)]
    stated_total: Option<BigDecimal>,
    regime: R,
}

impl<R: TaxRegime<Error = TaxError> + Clone> TryFrom<RawBill<R>> for Bill<R> {
    type Error = DocumentError;

    fn try_from(raw: RawBill<R>) -> Result<Self, Self::Error> {
        Self {
            number: raw.number,
            date: raw.date,
            supplier: raw.supplier,
            lines: raw.lines,
            discount: raw.discount,
            due_date: raw.due_date,
            order_number: raw.order_number,
            stated_total: raw.stated_total,
            regime: raw.regime,
        }
        .checked()
    }
}

impl<R: TaxRegime<Error = TaxError> + Clone> Bill<R> {
    /// Record a bill of `lines` from `supplier`, taxed under `regime`
    ///
    /// The lines were validated when they were built.
    ///
    /// # Errors
    ///
    /// [`DocumentError::EmptyNumber`] for a blank number, or [`DocumentError::NoLines`].
    pub fn new(
        number: impl Into<String>,
        date: NaiveDate,
        supplier: impl Into<String>,
        lines: Vec<PurchaseLine>,
        regime: R,
    ) -> Result<Self, DocumentError> {
        Self {
            number: number.into(),
            date,
            supplier: supplier.into(),
            lines,
            discount: None,
            due_date: None,
            order_number: None,
            stated_total: None,
            regime,
        }
        .checked()
    }

    /// The bill with `discount` taken off its subtotal, before tax
    ///
    /// Set it before [`Bill::with_stated_total`], which is checked against the discounted total.
    ///
    /// # Errors
    ///
    /// [`DocumentError::InvalidDiscount`] if the discount is out of range or more than the
    /// [`Document::subtotal`].
    pub fn with_discount(self, discount: Discount) -> Result<Self, DocumentError> {
        Self {
            discount: Some(discount),
            ..self
        }
        .checked()
    }

    /// The bill with payment due on `due_date`
    ///
    /// # Errors
    ///
    /// [`DocumentError::DueBeforeDate`] if that is before the bill's own date.
    pub fn with_due_date(self, due_date: NaiveDate) -> Result<Self, DocumentError> {
        Self {
            due_date: Some(due_date),
            ..self
        }
        .checked()
    }

    /// The bill as charging for the purchase order numbered `order_number`
    #[must_use]
    pub fn for_order(self, order_number: impl Into<String>) -> Self {
        Self {
            order_number: Some(order_number.into()),
            ..self
        }
    }

    /// The bill with the total the supplier printed, when it differs from the lines' by rounding
    ///
    /// # Errors
    ///
    /// [`DocumentError::StatedTotalMismatch`] if the difference is more than
    /// [`MAX_ROUND_OFF`](crate::purchases::MAX_ROUND_OFF).
    pub fn with_stated_total(self, stated_total: BigDecimal) -> Result<Self, DocumentError> {
        Self {
            stated_total: Some(stated_total),
            ..self
        }
        .checked()
    }

    /// This bill with its number trimmed, if it passes every construction rule
    fn checked(self) -> Result<Self, DocumentError> {
        let bill = Self {
            number: check_document(self.number, &self.lines)?,
            ..self
        };
        bill.check_discount()?;
        if let Some(due_date) = bill.due_date.filter(|due| *due < bill.date) {
            return Err(DocumentError::DueBeforeDate {
                due_date,
                date: bill.date,
            });
        }
        if let Some(stated) = &bill.stated_total {
            check_stated_total(stated, &bill.tax_breakdown()?.total)?;
        }
        Ok(bill)
    }

    /// What the supplier is owed: the stated total, or the lines' total with tax
    ///
    /// # Errors
    ///
    /// Any error from [`Document::tax_breakdown`].
    pub fn amount_payable(&self) -> Result<BigDecimal, DocumentError> {
        match &self.stated_total {
            Some(stated) => Ok(stated.clone()),
            None => Ok(self.tax_breakdown()?.total),
        }
    }

    /// Journal entries that record this bill: the payable credited with the amount owed, each
    /// line's cost debited to its account, and each recoverable tax debited to its account
    ///
    /// Pass them to [`TransactionBuilder::entry`](crate::ledger::TransactionBuilder::entry).
    ///
    /// # Errors
    ///
    /// [`DocumentError::Posting`] if the total is zero or a tax or round-off has no account,
    /// [`DocumentError::StatedTotalMismatch`] if the lines were edited away from the stated total,
    /// or any error from [`Document::tax_breakdown`].
    pub fn to_entries(&self, accounts: &PurchaseAccounts) -> Result<Vec<Entry>, DocumentError> {
        let posting = posting(
            &self.lines,
            self.line_tax_breakdowns()?,
            self.stated_total.clone(),
        )?;
        Ok(purchase_entries(&posting, accounts, Leg::side)?)
    }
}

/// What `lines`, priced as `breakdowns`, post, once the stated total is checked against them
pub(super) fn posting(
    lines: &[PurchaseLine],
    breakdowns: Vec<TaxBreakdown>,
    stated_total: Option<BigDecimal>,
) -> Result<PurchasePosting, DocumentError> {
    let posting = PurchasePosting {
        lines: lines
            .iter()
            .zip(breakdowns)
            .map(|(line, breakdown)| PostedLine {
                account: line.account.clone(),
                tax_recoverable: line.tax_recoverable,
                breakdown,
            })
            .collect(),
        stated_total,
        self_assessed: false,
    };
    if let Some(stated) = &posting.stated_total {
        check_stated_total(stated, &posting.lines_total())?;
    }
    Ok(posting)
}

impl<R: TaxRegime<Error = TaxError> + Clone> Document for Bill<R> {
    type Line = PurchaseLine;
    type Regime = R;
    type Error = DocumentError;

    fn number(&self) -> &str {
        &self.number
    }

    fn date(&self) -> NaiveDate {
        self.date
    }

    fn lines(&self) -> &[PurchaseLine] {
        &self.lines
    }

    fn document_discount(&self) -> Option<&Discount> {
        self.discount.as_ref()
    }

    fn regime(&self) -> R {
        self.regime.clone()
    }
}

impl<R: TaxRegime<Error = TaxError> + Clone> SupplierBill for Bill<R> {
    fn supplier(&self) -> &str {
        &self.supplier
    }

    fn order_number(&self) -> Option<&str> {
        self.order_number.as_deref()
    }
}
