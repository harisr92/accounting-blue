//! Bills received from suppliers under GST

use super::document::{GstBillLine, GstPurchaseDocument};
use super::itc::itc_deadline;
use super::reverse_charge::SelfInvoice;
use crate::document::discount::Discount;
use crate::document::error::DocumentError;
use crate::document::pricing::Document;
use crate::document::validation::check_document;
use crate::gst::invoice::{Gstin, SellerRegistration, StateCode};
use crate::gst::tax::GstRegime;
use crate::purchases::matching::SupplierBill;
use crate::purchases::posting::check_stated_total;
use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// A supplier's tax invoice or bill of supply, as its recipient records it
///
/// Whether it bears CGST and SGST or IGST follows from the supplier's state and the place of
/// supply. Deserialising goes through the same checks as [`GstBill::new`] and the `with_*`
/// methods.
///
/// # Example
///
/// ```
/// use accounting_core::gst::invoice::{GstLineItem, Gstin};
/// use accounting_core::gst::purchases::{gst_purchase_accounts, BlockedCredit, GstBill, GstBillLine,
///     GstPurchaseDocument, ItcEligibility};
/// use bigdecimal::BigDecimal;
/// use chrono::NaiveDate;
///
/// # fn main() -> Result<(), accounting_core::Error> {
/// let item = |code, name, rate| GstLineItem::new(code, name, BigDecimal::from(1),
///     BigDecimal::from(1000), BigDecimal::from(rate));
/// let bill = GstBill::new(
///     "S/104",
///     NaiveDate::from_ymd_opt(2025, 11, 15).unwrap(),
///     "Everything Traders",
///     Gstin::parse("27AAPFU0939F1ZV")?,
///     Gstin::parse("27AAPFU0939F2ZU")?,
///     vec![
///         item("4802", "Paper", 18)?.into(),
///         // No credit on staff lunches: the tax is part of their cost
///         GstBillLine::from(item("996331", "Catering", 5)?).with_account("staff-welfare")
///             .with_itc(ItcEligibility::Blocked(BlockedCredit::FoodHealthAndHire)),
///     ],
/// )?;
/// assert_eq!(bill.amount_payable()?, BigDecimal::from(2230));
/// assert_eq!(bill.claimable_itc()?.total(), BigDecimal::from(180));
///
/// let accounts = gst_purchase_accounts("payable", "supplies", "cgst-in", "sgst-in", "igst-in");
/// assert_eq!(bill.to_entries(&accounts)?.len(), 5);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawGstBill")]
pub struct GstBill {
    /// The supplier's own number for the bill
    pub number: String,
    /// Date the supplier issued it
    pub date: NaiveDate,
    /// Who is owed
    pub supplier_name: String,
    /// The supplier's registration
    pub supplier: SellerRegistration,
    /// The GSTIN the purchase was made under
    pub recipient: Gstin,
    /// What is billed
    pub lines: Vec<GstBillLine>,
    /// Place of supply, when it isn't the recipient's own state
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_of_supply: Option<StateCode>,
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
    /// Whether the recipient owes the tax to the government itself
    #[serde(default)]
    pub reverse_charge: bool,
    /// The recipient's own invoice, for a reverse charge on an unregistered supplier
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_invoice: Option<SelfInvoice>,
}

/// Unvalidated shape of a [`GstBill`], used when deserialising
#[derive(Deserialize)]
struct RawGstBill {
    number: String,
    date: NaiveDate,
    supplier_name: String,
    supplier: SellerRegistration,
    recipient: Gstin,
    lines: Vec<GstBillLine>,
    #[serde(default)]
    place_of_supply: Option<StateCode>,
    #[serde(default)]
    discount: Option<Discount>,
    #[serde(default)]
    due_date: Option<NaiveDate>,
    #[serde(default)]
    order_number: Option<String>,
    #[serde(default)]
    stated_total: Option<BigDecimal>,
    #[serde(default)]
    reverse_charge: bool,
    #[serde(default)]
    self_invoice: Option<SelfInvoice>,
}

impl TryFrom<RawGstBill> for GstBill {
    type Error = DocumentError;

    fn try_from(raw: RawGstBill) -> Result<Self, Self::Error> {
        Self {
            number: raw.number,
            date: raw.date,
            supplier_name: raw.supplier_name,
            supplier: raw.supplier,
            recipient: raw.recipient,
            lines: raw.lines,
            place_of_supply: raw.place_of_supply,
            discount: raw.discount,
            due_date: raw.due_date,
            order_number: raw.order_number,
            stated_total: raw.stated_total,
            reverse_charge: raw.reverse_charge,
            self_invoice: raw.self_invoice,
        }
        .checked()
    }
}

impl GstBill {
    /// Record a bill of `lines` from `supplier` to `recipient`, supplied in the recipient's state
    ///
    /// Pass the supplier's [`Gstin`] for a regular taxpayer.
    ///
    /// # Errors
    ///
    /// [`DocumentError::EmptyNumber`] for a blank number, or [`DocumentError::NoLines`].
    pub fn new(
        number: impl Into<String>,
        date: NaiveDate,
        supplier_name: impl Into<String>,
        supplier: impl Into<SellerRegistration>,
        recipient: Gstin,
        lines: Vec<GstBillLine>,
    ) -> Result<Self, DocumentError> {
        Self {
            number: number.into(),
            date,
            supplier_name: supplier_name.into(),
            supplier: supplier.into(),
            recipient,
            lines,
            place_of_supply: None,
            discount: None,
            due_date: None,
            order_number: None,
            stated_total: None,
            reverse_charge: false,
            self_invoice: None,
        }
        .checked()
    }

    /// The bill for a supply made in `place_of_supply`, such as a hotel stay in another state
    #[must_use]
    pub fn with_place_of_supply(self, place_of_supply: StateCode) -> Self {
        Self {
            place_of_supply: Some(place_of_supply),
            ..self
        }
    }

    /// The bill as one whose tax the recipient owes itself; the lines' rates are what it pays
    ///
    /// Set it before [`GstBill::with_stated_total`], which is then the total without tax.
    #[must_use]
    pub fn under_reverse_charge(self) -> Self {
        Self {
            reverse_charge: true,
            ..self
        }
    }

    /// The bill with the invoice the recipient issued itself for it
    #[must_use]
    pub fn with_self_invoice(self, self_invoice: SelfInvoice) -> Self {
        Self {
            self_invoice: Some(self_invoice),
            ..self
        }
    }

    /// The bill as charging for the purchase order numbered `order_number`
    #[must_use]
    pub fn for_order(self, order_number: impl Into<String>) -> Self {
        Self {
            order_number: Some(order_number.into()),
            ..self
        }
    }

    /// The bill with `discount` taken off its subtotal, before tax
    ///
    /// Set it before [`GstBill::with_stated_total`], which is checked against the discounted
    /// total.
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
            check_stated_total(stated, &bill.posting()?.lines_total())?;
        }
        Ok(bill)
    }

    /// Whether the recipient must issue itself an invoice: a reverse charge on an unregistered
    /// supplier
    #[must_use]
    pub fn needs_self_invoice(&self) -> bool {
        self.reverse_charge && self.supplier.gstin().is_none()
    }

    /// Last day to claim this bill's credit: see [`itc_deadline`]
    ///
    /// It runs from the self-invoice's date where there has to be one, since that is the document
    /// the credit is claimed on. `annual_return_filed` is when the annual return for that date's
    /// year was filed.
    #[must_use]
    pub fn itc_deadline(&self, annual_return_filed: Option<NaiveDate>) -> NaiveDate {
        let date = self
            .self_invoice
            .as_ref()
            .filter(|_| self.needs_self_invoice())
            .map_or(self.date, |self_invoice| self_invoice.date);
        itc_deadline(date, annual_return_filed)
    }
}

impl Document for GstBill {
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

    fn document_discount(&self) -> Option<&Discount> {
        self.discount.as_ref()
    }

    fn regime(&self) -> GstRegime {
        GstRegime {
            inter_state: self.is_inter_state(),
        }
    }
}

impl GstPurchaseDocument for GstBill {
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

impl SupplierBill for GstBill {
    fn supplier(&self) -> &str {
        &self.supplier_name
    }

    fn order_number(&self) -> Option<&str> {
        self.order_number.as_deref()
    }
}
