//! Compliance checks for GST bills and the debit notes against them
//!
//! [`validate_gst_bill`] and [`validate_gst_purchase_debit_note`] list every [`PurchaseIssue`]
//! found. The rules a purchase shares with an invoice come from
//! [`invoice::validation`](crate::gst::invoice::validation). An error means the document must not
//! be posted. What only puts the credit at risk is a warning, because the supplier is owed all
//! the same.

use super::bill::GstBill;
use super::debit_note::GstPurchaseDebitNote;
use super::document::GstPurchaseDocument;
use crate::document::validation::{self as rules, Issue, Severity, ValidationReport};
use crate::gst::invoice::types::invoice_number_error;
use crate::gst::invoice::validation::{hsn_master_issue, hsn_sac_shape_issue, line_fields_issue};
use crate::gst::invoice::{ComplianceIssue, GstLineItem, HsnMaster, InvoiceNumberError};
use bigdecimal::{BigDecimal, Zero};
use chrono::NaiveDate;

/// One rule a GST bill or debit note breaks
///
/// `line` fields count from 0; messages number lines from 1.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PurchaseIssue {
    /// A rule every GST document must meet
    #[error(transparent)]
    Document(#[from] ComplianceIssue),
    /// A registered supplier's bill number breaks the rule for tax invoices, which puts the credit
    /// at risk
    #[error("supplier's bill number {value}: {reason}")]
    SupplierNumber {
        /// The number on the bill
        value: String,
        /// The rule it breaks
        reason: InvoiceNumberError,
    },
    /// A supplier under composition or not registered charges tax, which it may not
    #[error("line {}: this supplier can't charge GST, but the line carries {rate}%", .line + 1)]
    TaxNotChargeable {
        /// Position of the line, from 0
        line: usize,
        /// The rate it carries
        rate: BigDecimal,
    },
    /// A reverse-charge bill has no taxed line, so there is no tax to pay
    #[error("reverse charge applies, but no line carries a GST rate")]
    ReverseChargeWithoutTax,
    /// A reverse charge on an unregistered supplier has no self-invoice yet
    #[error("a purchase under reverse charge from an unregistered supplier needs a self-invoice")]
    SelfInvoiceMissing,
    /// The self-invoice was issued too long after the supply was received
    #[error("self-invoice dated {date} was due by {due_by}")]
    SelfInvoiceLate {
        /// Date it was issued
        date: NaiveDate,
        /// Last day to issue it
        due_by: NaiveDate,
    },
    /// The supplier hasn't issued the credit note that makes a debit note count for GST
    #[error("the supplier's credit note for this debit note is not recorded")]
    SupplierCreditNoteMissing,
}

impl Issue for PurchaseIssue {
    fn severity(&self) -> Severity {
        match self {
            Self::Document(issue) => issue.severity(),
            Self::TaxNotChargeable { .. } => Severity::Error,
            Self::SupplierNumber { .. }
            | Self::ReverseChargeWithoutTax
            | Self::SelfInvoiceMissing
            | Self::SelfInvoiceLate { .. }
            | Self::SupplierCreditNoteMissing => Severity::Warning,
        }
    }
}

/// Check a GST bill against every rule, as of `as_of` and with the HSN/SAC codes in `master`
///
/// # Example
///
/// ```
/// use accounting_core::gst::invoice::{GstLineItem, Gstin, HsnMaster, SellerRegistration, StateCode};
/// use accounting_core::gst::purchases::{validate_gst_bill, GstBill, PurchaseIssue};
/// use bigdecimal::BigDecimal;
/// use chrono::NaiveDate;
///
/// # fn main() -> Result<(), accounting_core::Error> {
/// let date = NaiveDate::from_ymd_opt(2025, 11, 15).unwrap();
/// let line = GstLineItem::new("998314", "IT consulting", BigDecimal::from(1),
///     BigDecimal::from(1000), BigDecimal::from(18))?;
/// let supplier = SellerRegistration::Unregistered { state: StateCode::parse("27")? };
/// let bill = GstBill::new("7", date, "A Freelancer", supplier,
///     Gstin::parse("27AAPFU0939F1ZV")?, vec![line.into()])?;
///
/// // An unregistered supplier can't charge the 18%
/// let report = validate_gst_bill(&bill, date, HsnMaster::global());
/// assert!(matches!(report.issues(), [PurchaseIssue::TaxNotChargeable { line: 0, .. }]));
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn validate_gst_bill(
    bill: &GstBill,
    as_of: NaiveDate,
    master: &HsnMaster,
) -> ValidationReport<PurchaseIssue> {
    ValidationReport::new(
        purchase_errors(bill, as_of)
            .into_iter()
            .chain(shared_warnings(bill, bill.date, master))
            .chain(supplier_number_issue(bill))
            .chain(reverse_charge_issues(bill))
            .collect(),
    )
}

/// Check a buyer's debit note against every rule, as [`validate_gst_bill`] checks a bill
#[must_use]
pub fn validate_gst_purchase_debit_note(
    note: &GstPurchaseDebitNote,
    as_of: NaiveDate,
    master: &HsnMaster,
) -> ValidationReport<PurchaseIssue> {
    let unanswered = note
        .supplier_credit_note
        .is_none()
        .then_some(PurchaseIssue::SupplierCreditNoteMissing);
    ValidationReport::new(
        purchase_errors(note, as_of)
            .into_iter()
            .chain(shared_warnings(note, note.original.date, master))
            .chain(unanswered)
            .collect(),
    )
}

/// Only the error-severity issues of a bill or debit note
pub(super) fn purchase_errors<D: GstPurchaseDocument>(
    document: &D,
    as_of: NaiveDate,
) -> Vec<PurchaseIssue> {
    let shared = [
        rules::lines_present_rule(document),
        rules::discount_rule(document),
        rules::date_rule(document, as_of),
    ]
    .into_iter()
    .flatten()
    .map(ComplianceIssue::from);
    let same_party = document
        .supplier_registration()
        .gstin()
        .filter(|supplier| *supplier == document.recipient())
        .map(|supplier| ComplianceIssue::SameSellerAndBuyer(supplier.to_string()));
    shared
        .chain(per_line(document, hsn_sac_shape_issue))
        .chain(per_line(document, line_fields_issue))
        .chain(same_party)
        .map(PurchaseIssue::from)
        .chain(tax_not_chargeable(document))
        .collect()
}

/// Lines that carry a rate on a bill whose supplier may not charge tax; under a reverse charge the
/// rate is what the recipient pays
fn tax_not_chargeable<D: GstPurchaseDocument>(document: &D) -> Vec<PurchaseIssue> {
    if document.is_reverse_charge() || document.supplier_registration().charges_tax() {
        return Vec::new();
    }
    per_line(document, |line, item| {
        (!item.gst_rate.is_zero()).then(|| PurchaseIssue::TaxNotChargeable {
            line,
            rate: item.gst_rate.clone(),
        })
    })
}

/// The warnings a bill and a debit note can both have; rates are compared with the master's when
/// tax applies and `supply_date` is one its schedule covers
fn shared_warnings<D: GstPurchaseDocument>(
    document: &D,
    supply_date: NaiveDate,
    master: &HsnMaster,
) -> Vec<PurchaseIssue> {
    let taxed = document.is_reverse_charge() || document.supplier_registration().charges_tax();
    let schedule_applies = taxed && supply_date >= master.effective_from();
    let zero_value = rules::zero_value_rule(document)
        .into_iter()
        .map(ComplianceIssue::from);
    per_line(document, |line, item| {
        hsn_master_issue(line, item, master, schedule_applies)
    })
    .into_iter()
    .chain(zero_value)
    .map(PurchaseIssue::from)
    .collect()
}

/// The issue with a registered supplier's bill number; other suppliers number as they like
fn supplier_number_issue(bill: &GstBill) -> Option<PurchaseIssue> {
    bill.supplier.gstin()?;
    invoice_number_error(&bill.number).map(|reason| PurchaseIssue::SupplierNumber {
        value: bill.number.clone(),
        reason,
    })
}

/// The issues only a reverse charge can have
fn reverse_charge_issues(bill: &GstBill) -> Vec<PurchaseIssue> {
    let untaxed = (bill.reverse_charge && !bill.lines.iter().any(|line| line.item.charges_gst()))
        .then_some(PurchaseIssue::ReverseChargeWithoutTax);
    let self_invoice = match &bill.self_invoice {
        _ if !bill.needs_self_invoice() => None,
        None => Some(PurchaseIssue::SelfInvoiceMissing),
        Some(issued) => issued.is_late().then(|| PurchaseIssue::SelfInvoiceLate {
            date: issued.date,
            due_by: issued.due_by(),
        }),
    };
    untaxed.into_iter().chain(self_invoice).collect()
}

/// Issues found on each line by `check`, which is given the line's index and item
fn per_line<D: GstPurchaseDocument, I>(
    document: &D,
    check: impl Fn(usize, &GstLineItem) -> Option<I>,
) -> Vec<I> {
    document
        .lines()
        .iter()
        .enumerate()
        .filter_map(|(line, bill_line)| check(line, &bill_line.item))
        .collect()
}
