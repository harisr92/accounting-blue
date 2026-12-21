//! Why a trade document could not be built, priced or posted

use crate::document::discount::DiscountError;
use crate::document::posting::PostingError;
use crate::document::tax::TaxError;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

/// Why a trade document could not be built, priced or posted
#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    /// The document number is empty or only whitespace
    #[error("a document number cannot be empty")]
    EmptyNumber,
    /// The document has no lines
    #[error("a document needs at least one line")]
    NoLines,
    /// The document discount is out of range or more than the subtotal
    #[error("invalid document discount: {0}")]
    InvalidDiscount(#[from] DiscountError),
    /// A credit or debit note is dated before the document it corrects
    #[error("note dated {note_date} is before the document it corrects, dated {original_date}")]
    NoteBeforeOriginal {
        /// Date of the note
        note_date: NaiveDate,
        /// Date of the document it corrects
        original_date: NaiveDate,
    },
    /// A credit note credits more than the invoice it corrects was worth
    #[error("credit note total {credited} is more than its invoice's value {invoice_value}")]
    CreditExceedsInvoice {
        /// The note's total, tax included
        credited: BigDecimal,
        /// The invoice's value, tax included
        invoice_value: BigDecimal,
    },
    /// A debit note takes back more than the bill it corrects was worth
    #[error("debit note total {debited} is more than its bill's value {bill_value}")]
    DebitExceedsBill {
        /// The note's total, tax included
        debited: BigDecimal,
        /// The bill's value, tax included
        bill_value: BigDecimal,
    },
    /// The total the supplier states is too far from the lines' total to be rounding
    #[error("stated total {stated} does not match the total of the lines, {computed}")]
    StatedTotalMismatch {
        /// Total the supplier states
        stated: BigDecimal,
        /// Total worked out from the lines, tax included
        computed: BigDecimal,
    },
    /// Payment is due before the document's own date
    #[error("due date {due_date} is before the document's date {date}")]
    DueBeforeDate {
        /// Date payment is due
        due_date: NaiveDate,
        /// Date of the document
        date: NaiveDate,
    },
    /// A goods receipt names a line its order doesn't have; `order_line` counts from 0
    #[error("the order has no line {}", .order_line + 1)]
    UnknownOrderLine {
        /// Position of the line on the order, from 0
        order_line: usize,
    },
    /// A goods receipt's line receives nothing, or rejects less than nothing or more than came
    #[error("received {received} and rejected {rejected} are not possible quantities")]
    InvalidReceiptQuantity {
        /// Quantity that arrived
        received: BigDecimal,
        /// Quantity of it turned away
        rejected: BigDecimal,
    },
    /// The regime could not tax a line
    #[error(transparent)]
    Tax(#[from] TaxError),
    /// The document could not be posted to the accounts
    #[error(transparent)]
    Posting(#[from] PostingError),
}
