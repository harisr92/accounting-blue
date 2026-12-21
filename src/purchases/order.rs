//! Purchase orders: what a buyer commits to buy, before anything is owed
//!
//! A [`PurchaseOrder`] is priced like any other [`Document`] but never posts to the ledger: it
//! creates no debt until the supplier delivers and bills. How much of it has been received and
//! billed is worked out by [`order_progress`](crate::purchases::order_progress).

use crate::document::discount::Discount;
use crate::document::error::DocumentError;
use crate::document::line::{DocumentLine, LineItem};
use crate::document::pricing::Document;
use crate::document::tax::TaxRegime;
use crate::document::validation::check_document;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// An order for lines `L`, to be taxed under the regime `R`
///
/// # Example
///
/// ```
/// use accounting_core::document::{Document, FlatRate, LineItem};
/// use accounting_core::purchases::PurchaseOrder;
/// use bigdecimal::BigDecimal;
/// use chrono::NaiveDate;
///
/// # fn main() -> Result<(), accounting_core::Error> {
/// let chairs = LineItem::new("Chair", BigDecimal::from(10), BigDecimal::from(50),
///     BigDecimal::from(20))?;
/// let order = PurchaseOrder::new("PO-001", NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
///     "Chairs Ltd", vec![chairs], FlatRate::new("VAT"))?;
/// assert_eq!(order.tax_breakdown()?.total, BigDecimal::from(600));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "RawOrder<R, L>",
    bound(
        serialize = "R: Serialize, L: Serialize",
        deserialize = "R: TaxRegime + Clone + Deserialize<'de>, L: DocumentLine + Deserialize<'de>, \
                       DocumentError: From<<R as TaxRegime>::Error>"
    )
)]
pub struct PurchaseOrder<R, L = LineItem> {
    /// The buyer's order number
    pub number: String,
    /// Date the order was placed
    pub date: NaiveDate,
    /// Who it was placed with
    pub supplier: String,
    /// What is ordered
    pub lines: Vec<L>,
    /// Discount off the subtotal, before tax, shared across the lines by value
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discount: Option<Discount>,
    /// Date delivery is expected
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_date: Option<NaiveDate>,
    /// The regime the lines will be taxed under
    pub regime: R,
}

/// Unvalidated shape of a [`PurchaseOrder`], used when deserialising
#[derive(Deserialize)]
struct RawOrder<R, L> {
    number: String,
    date: NaiveDate,
    supplier: String,
    lines: Vec<L>,
    #[serde(default)]
    discount: Option<Discount>,
    #[serde(default)]
    expected_date: Option<NaiveDate>,
    regime: R,
}

impl<R, L> TryFrom<RawOrder<R, L>> for PurchaseOrder<R, L>
where
    R: TaxRegime + Clone,
    L: DocumentLine,
    DocumentError: From<R::Error>,
{
    type Error = DocumentError;

    fn try_from(raw: RawOrder<R, L>) -> Result<Self, Self::Error> {
        let order = Self {
            expected_date: raw.expected_date,
            ..Self::new(raw.number, raw.date, raw.supplier, raw.lines, raw.regime)?
        };
        match raw.discount {
            Some(discount) => order.with_discount(discount),
            None => Ok(order),
        }
    }
}

impl<R, L> PurchaseOrder<R, L>
where
    R: TaxRegime + Clone,
    L: DocumentLine,
    DocumentError: From<R::Error>,
{
    /// Create an order for `lines` from `supplier`, to be taxed under `regime`
    ///
    /// # Errors
    ///
    /// [`DocumentError::EmptyNumber`] for a blank number, or [`DocumentError::NoLines`].
    pub fn new(
        number: impl Into<String>,
        date: NaiveDate,
        supplier: impl Into<String>,
        lines: Vec<L>,
        regime: R,
    ) -> Result<Self, DocumentError> {
        let number = check_document(number.into(), &lines)?;
        Ok(Self {
            number,
            date,
            supplier: supplier.into(),
            lines,
            discount: None,
            expected_date: None,
            regime,
        })
    }

    /// The order with `discount` taken off its subtotal, before tax
    ///
    /// # Errors
    ///
    /// [`DocumentError::InvalidDiscount`] if the discount is out of range or more than the
    /// [`Document::subtotal`].
    pub fn with_discount(self, discount: Discount) -> Result<Self, DocumentError> {
        let order = Self {
            discount: Some(discount),
            ..self
        };
        order.check_discount()?;
        Ok(order)
    }

    /// The order with delivery expected on `expected_date`
    #[must_use]
    pub fn with_expected_date(self, expected_date: NaiveDate) -> Self {
        Self {
            expected_date: Some(expected_date),
            ..self
        }
    }
}

impl<R, L> Document for PurchaseOrder<R, L>
where
    R: TaxRegime + Clone,
    L: DocumentLine,
    DocumentError: From<R::Error>,
{
    type Line = L;
    type Regime = R;
    type Error = DocumentError;

    fn number(&self) -> &str {
        &self.number
    }

    fn date(&self) -> NaiveDate {
        self.date
    }

    fn lines(&self) -> &[L] {
        &self.lines
    }

    fn document_discount(&self) -> Option<&Discount> {
        self.discount.as_ref()
    }

    fn regime(&self) -> R {
        self.regime.clone()
    }
}
