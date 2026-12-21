//! Debit notes a buyer issues against a supplier's GST bill
//!
//! The note says what the buyer is taking off the bill, for goods returned or an amount
//! over-billed. Under GST the tax changes only through the credit note the *supplier* issues for
//! it (Section 34(1)), so record that one with
//! [`GstPurchaseDebitNote::with_supplier_credit_note`] when it comes.

use super::bill::GstBill;
use super::document::{GstBillLine, GstPurchaseDocument};
use crate::document::error::DocumentError;
use crate::document::pricing::Document;
use crate::document::validation::check_document;
use crate::gst::invoice::{Gstin, SellerRegistration, StateCode};
use crate::gst::tax::GstRegime;
use crate::purchases::debit_note::OriginalBill;
use crate::purchases::posting::check_stated_total;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// The credit note a supplier issued in answer to a debit note
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupplierCreditNote {
    /// The supplier's number for it
    pub number: String,
    /// Date the supplier issued it
    pub date: NaiveDate,
}

/// A buyer's debit note: it reduces what is owed on a [`GstBill`] and the credit claimed on it
///
/// This is not the debit note a seller issues to raise an invoice's value (Section 34(3)).
/// Deserialising goes through the same checks as [`GstPurchaseDebitNote::new`] and the `with_*`
/// methods.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawDebitNote")]
pub struct GstPurchaseDebitNote {
    /// The buyer's number for the note
    pub number: String,
    /// Date of issue
    pub date: NaiveDate,
    /// The bill the note corrects
    pub original: OriginalBill,
    /// Who is debited, the same as on the bill
    pub supplier_name: String,
    /// The supplier's registration, as on the bill
    pub supplier: SellerRegistration,
    /// The GSTIN the purchase was made under
    pub recipient: Gstin,
    /// Place of supply, when it isn't the recipient's own state
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_of_supply: Option<StateCode>,
    /// Whether the bill was under a reverse charge
    #[serde(default)]
    pub reverse_charge: bool,
    /// What is taken back: the value and tax each line takes off the bill
    pub lines: Vec<GstBillLine>,
    /// Total agreed with the supplier, when it is rounded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stated_total: Option<BigDecimal>,
    /// The credit note the supplier issued for it, once it has
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supplier_credit_note: Option<SupplierCreditNote>,
}

/// Unvalidated shape of a [`GstPurchaseDebitNote`], used when deserialising
#[derive(Deserialize)]
struct RawDebitNote {
    number: String,
    date: NaiveDate,
    original: OriginalBill,
    supplier_name: String,
    supplier: SellerRegistration,
    recipient: Gstin,
    #[serde(default)]
    place_of_supply: Option<StateCode>,
    #[serde(default)]
    reverse_charge: bool,
    lines: Vec<GstBillLine>,
    #[serde(default)]
    stated_total: Option<BigDecimal>,
    #[serde(default)]
    supplier_credit_note: Option<SupplierCreditNote>,
}

impl TryFrom<RawDebitNote> for GstPurchaseDebitNote {
    type Error = DocumentError;

    fn try_from(raw: RawDebitNote) -> Result<Self, Self::Error> {
        Self {
            number: raw.number,
            date: raw.date,
            original: raw.original,
            supplier_name: raw.supplier_name,
            supplier: raw.supplier,
            recipient: raw.recipient,
            place_of_supply: raw.place_of_supply,
            reverse_charge: raw.reverse_charge,
            lines: raw.lines,
            stated_total: raw.stated_total,
            supplier_credit_note: raw.supplier_credit_note,
        }
        .checked()
    }
}

impl GstPurchaseDebitNote {
    /// Create a debit note of `lines` against `bill`
    ///
    /// Give each line the account and [`ItcEligibility`](super::ItcEligibility) of the bill line
    /// it takes back, so the cost and the credit come off where they were posted.
    ///
    /// # Errors
    ///
    /// [`DocumentError::EmptyNumber`] or [`DocumentError::NoLines`],
    /// [`DocumentError::NoteBeforeOriginal`] for a note dated before the bill,
    /// [`DocumentError::DebitExceedsBill`] for a note worth more than the bill, or any error from
    /// [`Document::tax_breakdown`].
    pub fn new(
        bill: &GstBill,
        number: impl Into<String>,
        date: NaiveDate,
        lines: Vec<GstBillLine>,
    ) -> Result<Self, DocumentError> {
        Self {
            number: number.into(),
            date,
            original: OriginalBill {
                number: bill.number.clone(),
                date: bill.date,
                value: bill.tax_breakdown()?.total,
            },
            supplier_name: bill.supplier_name.clone(),
            supplier: bill.supplier.clone(),
            recipient: bill.recipient.clone(),
            place_of_supply: bill.place_of_supply.clone(),
            reverse_charge: bill.reverse_charge,
            lines,
            stated_total: None,
            supplier_credit_note: None,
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
        note.original.check_debited(note.tax_breakdown()?.total)?;
        if let Some(stated) = &note.stated_total {
            check_stated_total(stated, &note.posting()?.lines_total())?;
        }
        if let Some(credit_note) = &note.supplier_credit_note {
            check_document(credit_note.number.clone(), &note.lines)?;
            note.original.check_note_date(credit_note.date)?;
        }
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

    /// The note answered by the supplier's credit note numbered `number`, issued on `date`
    ///
    /// # Errors
    ///
    /// [`DocumentError::EmptyNumber`] for a blank number, or
    /// [`DocumentError::NoteBeforeOriginal`] if it is dated before the bill.
    pub fn with_supplier_credit_note(
        self,
        number: impl Into<String>,
        date: NaiveDate,
    ) -> Result<Self, DocumentError> {
        Self {
            supplier_credit_note: Some(SupplierCreditNote {
                number: number.into(),
                date,
            }),
            ..self
        }
        .checked()
    }
}

impl Document for GstPurchaseDebitNote {
    type Line = GstBillLine;
    type Regime = GstRegime;
    type Error = DocumentError;

    fn number(&self) -> &str {
        &self.number
    }

    fn date(&self) -> NaiveDate {
        self.date
    }

    fn lines(&self) -> &[GstBillLine] {
        &self.lines
    }

    fn regime(&self) -> GstRegime {
        GstRegime {
            inter_state: self.is_inter_state(),
        }
    }
}

impl GstPurchaseDocument for GstPurchaseDebitNote {
    fn supplier_registration(&self) -> &SellerRegistration {
        &self.supplier
    }

    fn recipient(&self) -> &Gstin {
        &self.recipient
    }

    fn other_place_of_supply(&self) -> Option<&StateCode> {
        self.place_of_supply.as_ref()
    }

    fn is_reverse_charge(&self) -> bool {
        self.reverse_charge
    }

    fn stated_total(&self) -> Option<&BigDecimal> {
        self.stated_total.as_ref()
    }
}
