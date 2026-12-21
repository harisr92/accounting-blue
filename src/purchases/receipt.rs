//! Goods receipts: what arrived against a purchase order, and what of it was turned away
//!
//! A [`GoodsReceipt`] doesn't post to the ledger. It is what
//! [`match_bill`](crate::purchases::match_bill) checks a bill's quantities against, so a supplier
//! is paid only for goods that came and were accepted.

use crate::document::error::DocumentError;
use crate::document::pricing::Document;
use crate::document::validation::check_document;
use crate::purchases::order::PurchaseOrder;
use bigdecimal::{BigDecimal, Signed, Zero};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// What arrived of one order line
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawReceiptLine")]
pub struct ReceiptLine {
    /// Position of the line on the order, from 0
    pub order_line: usize,
    /// Quantity that arrived
    pub received: BigDecimal,
    /// Quantity of it turned away, such as damaged goods
    pub rejected: BigDecimal,
}

/// Unvalidated shape of a [`ReceiptLine`], used when deserialising
#[derive(Deserialize)]
struct RawReceiptLine {
    order_line: usize,
    received: BigDecimal,
    #[serde(default)]
    rejected: BigDecimal,
}

impl TryFrom<RawReceiptLine> for ReceiptLine {
    type Error = DocumentError;

    fn try_from(raw: RawReceiptLine) -> Result<Self, Self::Error> {
        Self::new(raw.order_line, raw.received)?.with_rejected(raw.rejected)
    }
}

impl ReceiptLine {
    /// `received` units of the order line at `order_line`, all accepted
    ///
    /// # Errors
    ///
    /// [`DocumentError::InvalidReceiptQuantity`] if the quantity is not positive.
    pub fn new(order_line: usize, received: BigDecimal) -> Result<Self, DocumentError> {
        Self {
            order_line,
            received,
            rejected: BigDecimal::zero(),
        }
        .checked()
    }

    /// The line with `rejected` of the units turned away
    ///
    /// # Errors
    ///
    /// [`DocumentError::InvalidReceiptQuantity`] if that is negative or more than arrived.
    pub fn with_rejected(self, rejected: BigDecimal) -> Result<Self, DocumentError> {
        Self { rejected, ..self }.checked()
    }

    /// This line, if its quantities are possible
    fn checked(self) -> Result<Self, DocumentError> {
        if self.received.is_positive()
            && !self.rejected.is_negative()
            && self.rejected <= self.received
        {
            Ok(self)
        } else {
            Err(DocumentError::InvalidReceiptQuantity {
                received: self.received,
                rejected: self.rejected,
            })
        }
    }

    /// Quantity accepted: what arrived less what was turned away
    #[must_use]
    pub fn accepted(&self) -> BigDecimal {
        &self.received - &self.rejected
    }
}

/// Goods received against one purchase order
///
/// # Example
///
/// ```
/// use accounting_core::document::{LineItem, NoTax};
/// use accounting_core::purchases::{GoodsReceipt, PurchaseOrder, ReceiptLine};
/// use bigdecimal::BigDecimal;
/// use chrono::NaiveDate;
///
/// # fn main() -> Result<(), accounting_core::Error> {
/// let date = |day| NaiveDate::from_ymd_opt(2025, 3, day).unwrap();
/// let chairs = LineItem::new("Chair", BigDecimal::from(10), BigDecimal::from(50),
///     BigDecimal::from(0))?;
/// let order = PurchaseOrder::new("PO-001", date(1), "Chairs Ltd", vec![chairs], NoTax)?;
///
/// // Six arrive, one of them broken
/// let line = ReceiptLine::new(0, BigDecimal::from(6))?.with_rejected(BigDecimal::from(1))?;
/// let receipt = GoodsReceipt::new(&order, "GR-001", date(4), vec![line])?;
/// assert_eq!(receipt.lines[0].accepted(), BigDecimal::from(5));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawReceipt")]
pub struct GoodsReceipt {
    /// The buyer's number for the receipt
    pub number: String,
    /// Date the goods arrived
    pub date: NaiveDate,
    /// Number of the order they were delivered against
    pub order_number: String,
    /// What arrived, by order line
    pub lines: Vec<ReceiptLine>,
}

/// Unvalidated shape of a [`GoodsReceipt`], used when deserialising; whether the order has its
/// lines can only be checked against the order
#[derive(Deserialize)]
struct RawReceipt {
    number: String,
    date: NaiveDate,
    order_number: String,
    lines: Vec<ReceiptLine>,
}

impl TryFrom<RawReceipt> for GoodsReceipt {
    type Error = DocumentError;

    fn try_from(raw: RawReceipt) -> Result<Self, Self::Error> {
        Ok(Self {
            number: check_document(raw.number, &raw.lines)?,
            date: raw.date,
            order_number: raw.order_number,
            lines: raw.lines,
        })
    }
}

impl GoodsReceipt {
    /// Record `lines` arriving against `order`
    ///
    /// More may arrive than was ordered; the bill is what is held to the order.
    ///
    /// # Errors
    ///
    /// [`DocumentError::EmptyNumber`] or [`DocumentError::NoLines`], or
    /// [`DocumentError::UnknownOrderLine`] for a line the order doesn't have.
    pub fn new<R, L>(
        order: &PurchaseOrder<R, L>,
        number: impl Into<String>,
        date: NaiveDate,
        lines: Vec<ReceiptLine>,
    ) -> Result<Self, DocumentError>
    where
        PurchaseOrder<R, L>: Document,
    {
        let number = check_document(number.into(), &lines)?;
        match lines
            .iter()
            .find(|line| line.order_line >= order.lines.len())
        {
            Some(line) => Err(DocumentError::UnknownOrderLine {
                order_line: line.order_line,
            }),
            None => Ok(Self {
                number,
                date,
                order_number: order.number.clone(),
                lines,
            }),
        }
    }
}
