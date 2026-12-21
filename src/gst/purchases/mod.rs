//! Purchases under Indian GST: suppliers' bills, debit notes, input tax credit and reverse charge
//!
//! A [`GstBill`] records a supplier's tax invoice or bill of supply. Each [`GstBillLine`] says
//! whether its tax can be claimed ([`ItcEligibility`]); tax that can't is part of the cost. A
//! [`GstPurchaseDebitNote`] takes back part of a bill. It is the buyer's own paper: what changes
//! the GST is the credit note the supplier issues for it (Section 34), so the note records that
//! one's number when it comes.
//!
//! On a reverse-charge bill the supplier is owed the taxable value alone and the buyer owes the
//! tax to the government. When the supplier is not registered the buyer issues itself a
//! [`SelfInvoice`].
//!
//! [`itc_deadline`] is the last day to claim credit (Section 16(4)) and [`unpaid_reversal`] the
//! credit to give back on a bill left unpaid for 180 days (Rule 37). Orders are
//! [`GstPurchaseOrder`]s, matched to bills by [`match_bill`](crate::purchases::match_bill).
//!
//! The name `GstDebitNote` is left for the note a *seller* issues to raise an invoice's value
//! (Section 34(3)), which this crate doesn't have yet.
//!
//! Imports, input service distributors and compensation cess are not covered.

pub mod bill;
pub mod debit_note;
pub mod document;
pub mod itc;
pub mod posting;
pub mod reverse_charge;
pub mod validation;

pub use bill::GstBill;
pub use debit_note::{GstPurchaseDebitNote, SupplierCreditNote};
pub use document::{GstBillLine, GstPurchaseDocument, GstPurchaseOrder};
pub use itc::{
    itc_deadline, unpaid_reversal, BlockedCredit, ItcAmount, ItcEligibility, ItcStatus,
    UNPAID_REVERSAL_DAYS,
};
pub use posting::{gst_purchase_accounts, with_gst_reverse_charge, GstPurchaseError};
pub use reverse_charge::{SelfInvoice, SELF_INVOICE_DAYS};
pub use validation::{validate_gst_bill, validate_gst_purchase_debit_note, PurchaseIssue};

#[cfg(test)]
mod tests;
