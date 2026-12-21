//! What a GST bill and a debit note against it share: lines, parties, place of supply and pricing

use super::itc::{ItcAmount, ItcEligibility, ItcStatus};
use crate::document::discount::Discount;
use crate::document::error::DocumentError;
use crate::document::line::DocumentLine;
use crate::document::pricing::Document;
use crate::document::tax::{TaxBreakdown, TaxError};
use crate::gst::invoice::{GstLineItem, Gstin, SellerRegistration, StateCode};
use crate::gst::tax::{GstError, GstRegime};
use crate::purchases::line::CostedLine;
use crate::purchases::order::PurchaseOrder;
use crate::purchases::posting::{PostedLine, PurchasePosting};
use bigdecimal::BigDecimal;
use serde::{Deserialize, Serialize};

/// A purchase order priced under GST, with HSN/SAC codes on its lines
pub type GstPurchaseOrder = PurchaseOrder<GstRegime, GstLineItem>;

impl From<GstError> for DocumentError {
    fn from(error: GstError) -> Self {
        Self::Tax(TaxError::Regime(Box::new(error)))
    }
}

/// A line of a GST bill: a [`GstLineItem`], the account that bears its cost, the order line it
/// bills and whether its tax can be claimed
///
/// A plain [`GstLineItem`] converts into one with the default account and eligible credit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GstBillLine {
    /// What was bought, with its HSN/SAC code and rate
    pub item: GstLineItem,
    /// Account that bears the cost; the default account when unset
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Position, from 0, of the order line this bills
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_line: Option<usize>,
    /// Whether the tax can be claimed as input tax credit
    #[serde(default)]
    pub itc: ItcEligibility,
}

impl GstBillLine {
    /// The line with its cost borne by `account`
    #[must_use]
    pub fn with_account(self, account: impl Into<String>) -> Self {
        Self {
            account: Some(account.into()),
            ..self
        }
    }

    /// The line billing the order line at `order_line`, counted from 0
    #[must_use]
    pub fn for_order_line(self, order_line: usize) -> Self {
        Self {
            order_line: Some(order_line),
            ..self
        }
    }

    /// The line with its input tax credit classified as `itc`
    #[must_use]
    pub fn with_itc(self, itc: ItcEligibility) -> Self {
        Self { itc, ..self }
    }
}

impl From<GstLineItem> for GstBillLine {
    fn from(item: GstLineItem) -> Self {
        Self {
            item,
            account: None,
            order_line: None,
            itc: ItcEligibility::default(),
        }
    }
}

impl DocumentLine for GstBillLine {
    fn description(&self) -> &str {
        self.item.description()
    }

    fn quantity(&self) -> &BigDecimal {
        self.item.quantity()
    }

    fn unit_price(&self) -> &BigDecimal {
        self.item.unit_price()
    }

    fn discount(&self) -> Option<&Discount> {
        self.item.discount()
    }

    fn tax_rate(&self) -> &BigDecimal {
        self.item.tax_rate()
    }
}

impl CostedLine for GstBillLine {
    fn cost_account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    fn order_line(&self) -> Option<usize> {
        self.order_line
    }
}

/// A GST bill, or a debit note against one, as its recipient records it
pub trait GstPurchaseDocument:
    Document<Line = GstBillLine, Regime = GstRegime, Error = DocumentError>
{
    /// The supplier's registration, which says whether it may charge tax
    fn supplier_registration(&self) -> &SellerRegistration;

    /// The GSTIN the purchase was made under
    fn recipient(&self) -> &Gstin;

    /// Place of supply, when it isn't the recipient's own state
    fn other_place_of_supply(&self) -> Option<&StateCode>;

    /// Whether the recipient, not the supplier, owes the tax to the government
    fn is_reverse_charge(&self) -> bool;

    /// Total the supplier states, when it rounds
    fn stated_total(&self) -> Option<&BigDecimal>;

    /// Two-digit state code of the place of supply
    fn place_of_supply(&self) -> &str {
        self.other_place_of_supply()
            .map_or_else(|| self.recipient().state_code(), StateCode::as_str)
    }

    /// Whether the supply crosses a state border, so it bears IGST
    fn is_inter_state(&self) -> bool {
        self.supplier_registration().state() != self.place_of_supply()
    }

    /// Whether the tax is another state's CGST and SGST, such as on a hotel stay there: a
    /// recipient registered elsewhere can't claim it
    fn is_taxed_in_another_state(&self) -> bool {
        !self.is_inter_state() && self.place_of_supply() != self.recipient().state_code()
    }

    /// Whether `line`'s tax can be claimed, given its own eligibility and the place of supply
    fn itc_status(&self, line: &GstBillLine) -> ItcStatus {
        if self.is_taxed_in_another_state() {
            ItcStatus::PlaceOfSupplyRestricted
        } else if line.itc.is_eligible() {
            ItcStatus::Available
        } else {
            ItcStatus::Ineligible
        }
    }

    /// Tax on the lines whose credit has `status`
    ///
    /// # Errors
    ///
    /// Any error from [`Document::line_tax_breakdowns`].
    fn itc_with_status(&self, status: ItcStatus) -> Result<ItcAmount, DocumentError> {
        let breakdowns = self.line_tax_breakdowns()?;
        Ok(ItcAmount::from(
            &self
                .lines()
                .iter()
                .zip(&breakdowns)
                .filter(|(line, _)| self.itc_status(line) == status)
                .map(|(_, breakdown)| breakdown)
                .sum::<TaxBreakdown>(),
        ))
    }

    /// Input tax credit the recipient may claim on this document
    ///
    /// # Errors
    ///
    /// Any error from [`Document::line_tax_breakdowns`].
    fn claimable_itc(&self) -> Result<ItcAmount, DocumentError> {
        self.itc_with_status(ItcStatus::Available)
    }

    /// What this document posts to the ledger
    ///
    /// # Errors
    ///
    /// Any error from [`Document::line_tax_breakdowns`].
    fn posting(&self) -> Result<PurchasePosting, DocumentError> {
        let lines = self
            .lines()
            .iter()
            .zip(self.line_tax_breakdowns()?)
            .map(|(line, breakdown)| PostedLine {
                account: line.account.clone(),
                tax_recoverable: self.itc_status(line) == ItcStatus::Available,
                breakdown,
            })
            .collect();
        Ok(PurchasePosting {
            lines,
            stated_total: self.stated_total().cloned(),
            self_assessed: self.is_reverse_charge(),
        })
    }

    /// What the supplier is owed: the stated total, or the lines' total, leaving out the tax on a
    /// reverse charge
    ///
    /// # Errors
    ///
    /// Any error from [`Document::line_tax_breakdowns`].
    fn amount_payable(&self) -> Result<BigDecimal, DocumentError> {
        match self.stated_total() {
            Some(stated) => Ok(stated.clone()),
            None => Ok(self.posting()?.lines_total()),
        }
    }
}
