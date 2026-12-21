//! Ledger posting for GST bills and debit notes
//!
//! [`GstBill::to_entries`] posts through the core's
//! [`purchase_entries`]: the payable credited, each line's cost
//! debited with any tax that can't be claimed, and the rest of the tax debited to the input tax
//! accounts. Under a reverse charge the payable leaves the tax out, and the tax is credited to
//! the accounts named by [`with_gst_reverse_charge`].

use super::bill::GstBill;
use super::debit_note::GstPurchaseDebitNote;
use super::document::GstPurchaseDocument;
use super::validation::{purchase_errors, PurchaseIssue};
use crate::document::error::DocumentError;
use crate::document::posting::Leg;
use crate::gst::tax::{CGST_CODE, IGST_CODE, SGST_CODE};
use crate::purchases::posting::{
    check_stated_total, purchase_entries, PurchaseAccounts, PurchaseLeg,
};
use crate::types::{Entry, EntryType};

/// Why a GST bill or debit note could not be posted
#[derive(Debug, thiserror::Error)]
pub enum GstPurchaseError {
    /// The document breaks these error-severity rules
    #[error("document is not compliant ({} error(s)), first: {}", .0.len(), .0.first().map_or(String::new(), ToString::to_string))]
    NotCompliant(Vec<PurchaseIssue>),
    /// The document could not be priced or posted
    #[error(transparent)]
    Document(#[from] DocumentError),
}

/// Accounts for GST purchases: the payable, the default cost account, and the input tax accounts
/// for CGST, SGST and IGST
///
/// Add a round-off account with [`PurchaseAccounts::with_round_off`] and the reverse-charge
/// accounts with [`with_gst_reverse_charge`].
pub fn gst_purchase_accounts(
    payable: impl Into<String>,
    cost: impl Into<String>,
    cgst_input: impl Into<String>,
    sgst_input: impl Into<String>,
    igst_input: impl Into<String>,
) -> PurchaseAccounts {
    PurchaseAccounts::new(payable, cost)
        .with_input_tax(CGST_CODE, cgst_input)
        .with_input_tax(SGST_CODE, sgst_input)
        .with_input_tax(IGST_CODE, igst_input)
}

/// `accounts` with the tax owed under a reverse charge credited to these CGST, SGST and IGST
/// accounts
///
/// Keep them apart from the output tax on sales: reverse-charge tax must be paid in cash, not out
/// of input tax credit.
#[must_use]
pub fn with_gst_reverse_charge(
    accounts: PurchaseAccounts,
    cgst_payable: impl Into<String>,
    sgst_payable: impl Into<String>,
    igst_payable: impl Into<String>,
) -> PurchaseAccounts {
    accounts
        .with_self_assessed_tax(CGST_CODE, cgst_payable)
        .with_self_assessed_tax(SGST_CODE, sgst_payable)
        .with_self_assessed_tax(IGST_CODE, igst_payable)
}

impl GstBill {
    /// Journal entries that record this bill
    ///
    /// The bill is checked as of its own date, so the future-date rule doesn't apply. Warnings
    /// don't block the posting.
    ///
    /// # Errors
    ///
    /// [`GstPurchaseError::NotCompliant`] if the bill breaks an error-severity rule, or
    /// [`GstPurchaseError::Document`] if it can't be priced, its lines were edited away from the
    /// stated total, its total is zero, or a tax or round-off has no account.
    pub fn to_entries(&self, accounts: &PurchaseAccounts) -> Result<Vec<Entry>, GstPurchaseError> {
        document_entries(self, accounts, Leg::side)
    }
}

impl GstPurchaseDebitNote {
    /// Journal entries that record this note: a bill's legs on the opposite sides
    ///
    /// Pass a purchase returns account as `accounts.cost` to keep returns apart from purchases.
    ///
    /// # Errors
    ///
    /// As [`GstBill::to_entries`].
    pub fn to_entries(&self, accounts: &PurchaseAccounts) -> Result<Vec<Entry>, GstPurchaseError> {
        document_entries(self, accounts, |leg| leg.side().opposite())
    }
}

/// The entries of a document that breaks no error-severity rule on its own date, each on the side `side` gives its leg
fn document_entries<D: GstPurchaseDocument>(
    document: &D,
    accounts: &PurchaseAccounts,
    side: impl Fn(&PurchaseLeg) -> EntryType,
) -> Result<Vec<Entry>, GstPurchaseError> {
    let errors = purchase_errors(document, document.date());
    if !errors.is_empty() {
        return Err(GstPurchaseError::NotCompliant(errors));
    }
    let posting = document.posting()?;
    if let Some(stated) = &posting.stated_total {
        check_stated_total(stated, &posting.lines_total())?;
    }
    Ok(purchase_entries(&posting, accounts, side).map_err(DocumentError::from)?)
}
