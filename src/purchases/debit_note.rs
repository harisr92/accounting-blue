//! Debit notes against suppliers' bills under any tax regime
//!
//! A buyer issues a [`DebitNote`] to reduce what it owes on a bill: goods returned, or an amount
//! over-billed. The note is built from the [`Bill`] it corrects, so it names the same supplier
//! under the same regime, and it records the bill as an [`OriginalBill`]. It may not be dated
//! before the bill, nor take back more than the bill was worth. [`DebitNote::to_entries`] posts it
//! as the reverse of a bill.

use crate::document::error::DocumentError;
use crate::document::posting::Leg;
use crate::document::pricing::Document;
use crate::document::tax::{TaxError, TaxRegime};
use crate::document::validation::check_document;
use crate::purchases::bill::{posting, Bill};
use crate::purchases::line::PurchaseLine;
use crate::purchases::posting::{check_stated_total, purchase_entries, PurchaseAccounts};
use crate::types::Entry;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// The bill a debit note corrects
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalBill {
    /// The supplier's bill number
    pub number: String,
    /// Date of the bill
    pub date: NaiveDate,
    /// Total of the bill's lines, tax included, before the supplier's rounding: the most the note
    /// may take back
    pub value: BigDecimal,
}

impl OriginalBill {
    /// Check a note dated `note_date` doesn't come before the bill
    ///
    /// # Errors
    ///
    /// [`DocumentError::NoteBeforeOriginal`] if it does.
    pub fn check_note_date(&self, note_date: NaiveDate) -> Result<(), DocumentError> {
        if note_date < self.date {
            Err(DocumentError::NoteBeforeOriginal {
                note_date,
                original_date: self.date,
            })
        } else {
            Ok(())
        }
    }

    /// Check a note doesn't take back more than the bill was worth
    ///
    /// # Errors
    ///
    /// [`DocumentError::DebitExceedsBill`] if `debited`, the note's total with tax, is more.
    pub fn check_debited(&self, debited: BigDecimal) -> Result<(), DocumentError> {
        if debited > self.value {
            Err(DocumentError::DebitExceedsBill {
                debited,
                bill_value: self.value.clone(),
            })
        } else {
            Ok(())
        }
    }
}

/// A debit note: the buyer reduces what it owes on a supplier's bill
///
/// Deserialising goes through the same checks as [`DebitNote::new`] and
/// [`DebitNote::with_stated_total`].
///
/// # Example
///
/// ```
/// use accounting_core::document::{FlatRate, LineItem};
/// use accounting_core::purchases::{Bill, DebitNote, PurchaseAccounts};
/// use accounting_core::EntryType;
/// use bigdecimal::BigDecimal;
/// use chrono::NaiveDate;
///
/// # fn main() -> Result<(), accounting_core::Error> {
/// let line = |quantity| LineItem::new("Chair", BigDecimal::from(quantity), BigDecimal::from(50),
///     BigDecimal::from(20));
/// let date = |day| NaiveDate::from_ymd_opt(2025, 3, day).unwrap();
/// let bill = Bill::new("S-104", date(1), "Chairs Ltd", vec![line(10)?.into()], FlatRate::new("VAT"))?;
///
/// // Two chairs go back
/// let note = DebitNote::new(&bill, "DN-001", date(5), vec![line(2)?.into()])?;
/// let accounts = PurchaseAccounts::new("payable", "purchase returns").with_input_tax("VAT", "vat");
/// let entries = note.to_entries(&accounts)?;
/// assert_eq!(entries[0].entry_type, EntryType::Debit);
/// assert_eq!(entries[0].amount, BigDecimal::from(120));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "RawDebitNote<R>",
    bound(deserialize = "R: TaxRegime<Error = TaxError> + Clone + Deserialize<'de>")
)]
pub struct DebitNote<R> {
    /// The buyer's number for the note
    pub number: String,
    /// Date of issue
    pub date: NaiveDate,
    /// The bill the note corrects
    pub original: OriginalBill,
    /// Who is debited, the same as on the bill
    pub supplier: String,
    /// What is taken back: the value and tax each line takes off the bill
    pub lines: Vec<PurchaseLine>,
    /// Total agreed with the supplier, when it is rounded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stated_total: Option<BigDecimal>,
    /// The regime the bill was taxed under
    pub regime: R,
}

/// Unvalidated shape of a [`DebitNote`], used when deserialising
#[derive(Deserialize)]
struct RawDebitNote<R> {
    number: String,
    date: NaiveDate,
    original: OriginalBill,
    supplier: String,
    lines: Vec<PurchaseLine>,
    #[serde(default)]
    stated_total: Option<BigDecimal>,
    regime: R,
}

impl<R: TaxRegime<Error = TaxError> + Clone> TryFrom<RawDebitNote<R>> for DebitNote<R> {
    type Error = DocumentError;

    fn try_from(raw: RawDebitNote<R>) -> Result<Self, Self::Error> {
        Self {
            number: raw.number,
            date: raw.date,
            original: raw.original,
            supplier: raw.supplier,
            lines: raw.lines,
            stated_total: raw.stated_total,
            regime: raw.regime,
        }
        .checked()
    }
}

impl<R: TaxRegime<Error = TaxError> + Clone> DebitNote<R> {
    /// Create a debit note of `lines` against `bill`
    ///
    /// Give each line the account and tax recovery of the bill line it takes back, so the cost and
    /// the input tax come off where they were posted.
    ///
    /// # Errors
    ///
    /// [`DocumentError::EmptyNumber`] or [`DocumentError::NoLines`],
    /// [`DocumentError::NoteBeforeOriginal`] for a note dated before the bill,
    /// [`DocumentError::DebitExceedsBill`] for a note worth more than the bill, or any error from
    /// [`Document::tax_breakdown`].
    pub fn new(
        bill: &Bill<R>,
        number: impl Into<String>,
        date: NaiveDate,
        lines: Vec<PurchaseLine>,
    ) -> Result<Self, DocumentError> {
        Self {
            number: number.into(),
            date,
            original: OriginalBill {
                number: bill.number.clone(),
                date: bill.date,
                value: bill.tax_breakdown()?.total,
            },
            supplier: bill.supplier.clone(),
            lines,
            stated_total: None,
            regime: bill.regime.clone(),
        }
        .checked()
    }

    /// This note with its number trimmed, if it passes every construction rule
    fn checked(self) -> Result<Self, DocumentError> {
        let note = Self {
            number: check_document(self.number, &self.lines)?,
            ..self
        };
        note.original.check_note_date(note.date)?;
        let debited = note.tax_breakdown()?.total;
        if let Some(stated) = &note.stated_total {
            check_stated_total(stated, &debited)?;
        }
        note.original.check_debited(debited)?;
        Ok(note)
    }

    /// The note with a total rounded as the supplier rounds, so a full return clears the payable
    ///
    /// # Errors
    ///
    /// [`DocumentError::StatedTotalMismatch`] if it differs from the lines' total by more than
    /// [`MAX_ROUND_OFF`](crate::purchases::MAX_ROUND_OFF).
    pub fn with_stated_total(self, stated_total: BigDecimal) -> Result<Self, DocumentError> {
        Self {
            stated_total: Some(stated_total),
            ..self
        }
        .checked()
    }

    /// Journal entries that record this note: a bill's legs on the opposite sides
    ///
    /// Pass a purchase returns account as `accounts.cost` to keep returns apart from purchases;
    /// lines that name their own account still post there.
    ///
    /// # Errors
    ///
    /// As [`Bill::to_entries`].
    pub fn to_entries(&self, accounts: &PurchaseAccounts) -> Result<Vec<Entry>, DocumentError> {
        let posting = posting(
            &self.lines,
            self.line_tax_breakdowns()?,
            self.stated_total.clone(),
        )?;
        Ok(purchase_entries(&posting, accounts, |leg| {
            leg.side().opposite()
        })?)
    }
}

impl<R: TaxRegime<Error = TaxError> + Clone> Document for DebitNote<R> {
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

    fn regime(&self) -> R {
        self.regime.clone()
    }
}
