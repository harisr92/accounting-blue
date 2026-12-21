//! Matching a supplier's bill to its order and to what was received, before it is approved
//!
//! [`match_bill`] runs a three-way match: the bill's quantities against the goods accepted and the
//! quantity ordered, and its prices against the order's. Services have no goods receipt, so the
//! caller asks for a two-way match against the order alone. The outcome is a [`ValidationReport`]
//! of every [`MatchIssue`]: an error means the bill shouldn't be paid as it stands.
//!
//! Bills and receipts count towards an order by naming its number. Debit notes don't reopen an
//! order: put replacements for returned goods on a new one.

use crate::document::error::DocumentError;
use crate::document::line::DocumentLine;
use crate::document::pricing::{price_lines, Document};
use crate::document::tax::TaxRegime;
use crate::document::validation::{Issue, Severity, ValidationReport};
use crate::money::{percent_of, round_money, MONEY_SCALE};
use crate::purchases::line::CostedLine;
use crate::purchases::order::PurchaseOrder;
use crate::purchases::receipt::{GoodsReceipt, ReceiptLine};
use bigdecimal::{BigDecimal, Zero};
use chrono::NaiveDate;

/// A supplier's bill that can be matched to an order
pub trait SupplierBill: Document<Line: CostedLine, Error = DocumentError> {
    /// Who issued the bill
    fn supplier(&self) -> &str;

    /// Number of the order it bills; `None` when there was none
    fn order_number(&self) -> Option<&str>;
}

/// How far a bill may exceed its order before it is an error
///
/// The default allows nothing over. A line's value may always be one minor unit out, which
/// rounding part of an order can cause.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchTolerance {
    /// Percentage a price may be above the order's
    pub price_percent: BigDecimal,
    /// Percentage a quantity may be above what was ordered or accepted
    pub quantity_percent: BigDecimal,
}

impl MatchTolerance {
    /// Whether `billed` is within the quantity tolerance of `limit`
    fn allows_quantity(&self, billed: &BigDecimal, limit: &BigDecimal) -> bool {
        *billed <= limit + percent_of(limit, &self.quantity_percent)
    }
}

/// How far one order line has got
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineProgress {
    /// Quantity ordered
    pub ordered: BigDecimal,
    /// Quantity received and accepted
    pub accepted: BigDecimal,
    /// Quantity billed
    pub billed: BigDecimal,
}

impl LineProgress {
    /// Quantity still to come; zero once everything ordered has been accepted
    #[must_use]
    pub fn to_receive(&self) -> BigDecimal {
        (&self.ordered - &self.accepted).max(BigDecimal::zero())
    }

    /// Quantity accepted but not yet billed; zero once every accepted unit has been
    #[must_use]
    pub fn to_bill(&self) -> BigDecimal {
        (&self.accepted - &self.billed).max(BigDecimal::zero())
    }
}

/// A way a bill disagrees with its order or receipts
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MatchIssue {
    /// The bill names another order, or none
    #[error("bill is for order {}, not {order}", .billed.as_deref().unwrap_or("(none)"))]
    OrderMismatch {
        /// Order number on the bill
        billed: Option<String>,
        /// Number of the order it was matched to
        order: String,
    },
    /// The bill came from someone other than the order's supplier
    #[error("bill is from {billed}, but {ordered} was given the order")]
    SupplierMismatch {
        /// Supplier on the bill
        billed: String,
        /// Supplier on the order
        ordered: String,
    },
    /// A bill with this number from this supplier was already entered
    #[error("bill {0} was already entered")]
    DuplicateBill(String),
    /// A bill line names no line of the order; `line` counts from 0
    #[error("line {}: not on the order", .line + 1)]
    NotOrdered {
        /// Position of the line on the bill, from 0
        line: usize,
    },
    /// More has been billed than was ordered; `order_line` counts from 0
    #[error("order line {}: {billed} billed, {ordered} ordered", .order_line + 1)]
    BilledOverOrdered {
        /// Position of the line on the order, from 0
        order_line: usize,
        /// Quantity on this bill and the earlier ones
        billed: BigDecimal,
        /// Quantity ordered
        ordered: BigDecimal,
    },
    /// More has been billed than was received and accepted; `order_line` counts from 0
    #[error("order line {}: {billed} billed, {accepted} accepted", .order_line + 1)]
    BilledOverAccepted {
        /// Position of the line on the order, from 0
        order_line: usize,
        /// Quantity on this bill and the earlier ones
        billed: BigDecimal,
        /// Quantity received and accepted
        accepted: BigDecimal,
    },
    /// A line costs more than the order's price for its quantity; `line` counts from 0
    #[error("line {}: billed {billed}, {expected} at the order's price", .line + 1)]
    PriceAboveOrder {
        /// Position of the line on the bill, from 0
        line: usize,
        /// Taxable value billed, after discounts
        billed: BigDecimal,
        /// Taxable value of that quantity at the order's price, after discounts
        expected: BigDecimal,
    },
    /// A line costs less than the order's price for its quantity; `line` counts from 0
    #[error("line {}: billed {billed}, {expected} at the order's price", .line + 1)]
    PriceBelowOrder {
        /// Position of the line on the bill, from 0
        line: usize,
        /// Taxable value billed, after discounts
        billed: BigDecimal,
        /// Taxable value of that quantity at the order's price, after discounts
        expected: BigDecimal,
    },
    /// The bill is dated before the order was placed
    #[error("bill dated {bill_date} is before the order dated {order_date}")]
    BillBeforeOrder {
        /// Date of the bill
        bill_date: NaiveDate,
        /// Date of the order
        order_date: NaiveDate,
    },
}

impl Issue for MatchIssue {
    fn severity(&self) -> Severity {
        match self {
            Self::OrderMismatch { .. }
            | Self::SupplierMismatch { .. }
            | Self::DuplicateBill(_)
            | Self::NotOrdered { .. }
            | Self::BilledOverOrdered { .. }
            | Self::BilledOverAccepted { .. }
            | Self::PriceAboveOrder { .. } => Severity::Error,
            Self::PriceBelowOrder { .. } | Self::BillBeforeOrder { .. } => Severity::Warning,
        }
    }
}

/// Whether two names or numbers are the same but for case and surrounding space
fn same_text(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether two bills are the same one entered twice: same supplier and number, ignoring case
#[must_use]
pub fn same_bill<B: SupplierBill>(a: &B, b: &B) -> bool {
    same_text(a.supplier(), b.supplier()) && same_text(a.number(), b.number())
}

/// How much of each of `order`'s lines has been accepted and billed, in order
///
/// Receipts and bills that name another order, or none, are left out.
#[must_use]
pub fn order_progress<R, L, B>(
    order: &PurchaseOrder<R, L>,
    receipts: &[GoodsReceipt],
    bills: &[B],
) -> Vec<LineProgress>
where
    L: DocumentLine,
    B: SupplierBill,
{
    let accepted = |index| {
        receipts
            .iter()
            .filter(|receipt| same_text(&receipt.order_number, &order.number))
            .flat_map(|receipt| &receipt.lines)
            .filter(|line| line.order_line == index)
            .map(ReceiptLine::accepted)
            .sum()
    };
    let billed = |index| {
        bills
            .iter()
            .filter(|bill| is_for_order(*bill, &order.number))
            .map(|bill| billed_quantity(bill, index))
            .sum()
    };
    order
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| LineProgress {
            ordered: line.quantity().clone(),
            accepted: accepted(index),
            billed: billed(index),
        })
        .collect()
}

/// Whether `bill` names the order numbered `order_number`
fn is_for_order<B: SupplierBill>(bill: &B, order_number: &str) -> bool {
    bill.order_number()
        .is_some_and(|number| same_text(number, order_number))
}

/// Quantity `bill` charges for the order line at `order_line`
fn billed_quantity<B: SupplierBill>(bill: &B, order_line: usize) -> BigDecimal {
    bill.lines()
        .iter()
        .filter(|line| line.order_line() == Some(order_line))
        .map(DocumentLine::quantity)
        .sum()
}

/// Match `bill` to `order`, to the goods received, and to the bills already entered
///
/// Pass every receipt against the order as `receipts`; an empty slice means nothing has arrived,
/// so anything billed is an error. Pass `None` for a two-way match against the order alone, for
/// services. `earlier_bills` are those already entered, for this order or not: they add to the
/// quantity billed and show up a bill entered twice.
///
/// Prices are compared after every discount and before tax.
///
/// # Errors
///
/// Any error from pricing the order or the bill ([`Document::line_tax_breakdowns`]). A bill that
/// disagrees with its order is not an error here; it is in the report.
pub fn match_bill<R, L, B>(
    order: &PurchaseOrder<R, L>,
    receipts: Option<&[GoodsReceipt]>,
    earlier_bills: &[B],
    bill: &B,
    tolerance: &MatchTolerance,
) -> Result<ValidationReport<MatchIssue>, DocumentError>
where
    R: TaxRegime + Clone,
    L: DocumentLine,
    B: SupplierBill,
    DocumentError: From<R::Error>,
{
    let progress = order_progress(order, receipts.unwrap_or_default(), earlier_bills);
    let issues = [
        header_issues(order, earlier_bills, bill),
        quantity_issues(&progress, receipts.is_some(), bill, tolerance),
        price_issues(order, bill, tolerance)?,
    ];
    Ok(ValidationReport::new(
        issues.into_iter().flatten().collect(),
    ))
}

/// Issues with the bill as a whole: its order, supplier, number and date
fn header_issues<R, L, B: SupplierBill>(
    order: &PurchaseOrder<R, L>,
    earlier_bills: &[B],
    bill: &B,
) -> Vec<MatchIssue> {
    let order_mismatch = (!is_for_order(bill, &order.number)).then(|| MatchIssue::OrderMismatch {
        billed: bill.order_number().map(str::to_string),
        order: order.number.clone(),
    });
    let supplier_mismatch =
        (!same_text(bill.supplier(), &order.supplier)).then(|| MatchIssue::SupplierMismatch {
            billed: bill.supplier().to_string(),
            ordered: order.supplier.clone(),
        });
    let duplicate = earlier_bills
        .iter()
        .any(|earlier| same_bill(earlier, bill))
        .then(|| MatchIssue::DuplicateBill(bill.number().to_string()));
    let early = (bill.date() < order.date).then(|| MatchIssue::BillBeforeOrder {
        bill_date: bill.date(),
        order_date: order.date,
    });
    [order_mismatch, supplier_mismatch, duplicate, early]
        .into_iter()
        .flatten()
        .collect()
}

/// Lines not on the order, then order lines billed beyond what was ordered or accepted
fn quantity_issues<B: SupplierBill>(
    progress: &[LineProgress],
    needs_receipt: bool,
    bill: &B,
    tolerance: &MatchTolerance,
) -> Vec<MatchIssue> {
    let not_ordered = bill.lines().iter().enumerate().filter_map(|(line, item)| {
        item.order_line()
            .is_none_or(|index| index >= progress.len())
            .then_some(MatchIssue::NotOrdered { line })
    });
    let over_billed = progress
        .iter()
        .enumerate()
        .map(|(order_line, earlier)| (order_line, earlier, billed_quantity(bill, order_line)))
        .filter(|(_, _, quantity)| !quantity.is_zero())
        .flat_map(|(order_line, earlier, quantity)| {
            let billed = &earlier.billed + quantity;
            let over_ordered = (!tolerance.allows_quantity(&billed, &earlier.ordered)).then(|| {
                MatchIssue::BilledOverOrdered {
                    order_line,
                    billed: billed.clone(),
                    ordered: earlier.ordered.clone(),
                }
            });
            let over_accepted = (needs_receipt
                && !tolerance.allows_quantity(&billed, &earlier.accepted))
            .then(|| MatchIssue::BilledOverAccepted {
                order_line,
                billed: billed.clone(),
                accepted: earlier.accepted.clone(),
            });
            [over_ordered, over_accepted].into_iter().flatten()
        });
    not_ordered.chain(over_billed).collect()
}

/// Bill lines whose value differs from the order's price for their quantity
fn price_issues<R, L, B>(
    order: &PurchaseOrder<R, L>,
    bill: &B,
    tolerance: &MatchTolerance,
) -> Result<Vec<MatchIssue>, DocumentError>
where
    R: TaxRegime + Clone,
    L: DocumentLine,
    B: SupplierBill,
    DocumentError: From<R::Error>,
{
    let ordered = price_lines(order)?.breakdowns;
    let billed = price_lines(bill)?.breakdowns;
    Ok(bill
        .lines()
        .iter()
        .zip(billed)
        .enumerate()
        .filter_map(|(line, (item, breakdown))| {
            let index = item.order_line()?;
            let (order_line, order_value) = (order.lines.get(index)?, ordered.get(index)?);
            if order_line.quantity().is_zero() {
                return None; // no price to compare with, and already billed over what was ordered
            }
            let expected = round_money(
                &(&order_value.taxable_value * item.quantity() / order_line.quantity()),
            );
            price_issue(line, breakdown.taxable_value, expected, tolerance)
        })
        .collect())
}

/// The issue, if any, with a line billed at `billed` when the order's price comes to `expected`
fn price_issue(
    line: usize,
    billed: BigDecimal,
    expected: BigDecimal,
    tolerance: &MatchTolerance,
) -> Option<MatchIssue> {
    let minor_unit = BigDecimal::new(1.into(), MONEY_SCALE);
    if billed > &expected + percent_of(&expected, &tolerance.price_percent) + &minor_unit {
        Some(MatchIssue::PriceAboveOrder {
            line,
            billed,
            expected,
        })
    } else if &billed + &minor_unit < expected {
        Some(MatchIssue::PriceBelowOrder {
            line,
            billed,
            expected,
        })
    } else {
        None
    }
}
