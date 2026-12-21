//! Input tax credit: which tax can be claimed, by when, and when it must be given back
//!
//! The buyer classifies each line with an [`ItcEligibility`]; an HSN/SAC code alone can't say,
//! since the same car is blocked for an office and allowed for a taxi firm. [`itc_deadline`] is
//! the last day to claim (Section 16(4)), and [`unpaid_reversal`] is the credit to reverse on a
//! bill not paid within 180 days (Rule 37).

use super::bill::GstBill;
use super::document::GstPurchaseDocument;
use crate::document::error::DocumentError;
use crate::document::posting::{legs_to_entries, Leg, PostingError};
use crate::document::tax::TaxBreakdown;
use crate::gst::invoice::note::november_after_year_of;
use crate::gst::tax::{CGST_CODE, IGST_CODE, SGST_CODE};
use crate::money::round_money;
use crate::purchases::posting::{PurchaseAccounts, PurchaseLeg};
use crate::types::{Entry, EntryType};
use bigdecimal::{BigDecimal, Signed, Zero};
use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};

/// Days from a bill's date within which the supplier must be paid to keep the credit (second
/// proviso to Section 16(2))
pub const UNPAID_REVERSAL_DAYS: u64 = 180;

/// Memo of the entry that holds credit reversed on an unpaid bill
const ON_HOLD_MEMO: &str = "ITC on hold";

/// Why Section 17(5) of the CGST Act blocks the credit on a purchase
///
/// Each category has exceptions, such as goods bought to sell again: mark those lines
/// [`ItcEligibility::Eligible`]. The clauses that turn on the supplier or on a demand rather than
/// on what was bought (composition suppliers, non-residents, tax paid after fraud) are left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockedCredit {
    /// Clause (a): motor vehicles for up to 13 people
    MotorVehicles,
    /// Clause (aa): vessels and aircraft
    VesselsAndAircraft,
    /// Clause (ab): insurance, servicing and repair of blocked vehicles, vessels and aircraft
    VehicleUpkeep,
    /// Clause (b)(i): food, catering, beauty and health services, vehicle hire, life and health
    /// insurance
    FoodHealthAndHire,
    /// Clause (b)(ii): membership of a club or a fitness centre
    ClubMembership,
    /// Clause (b)(iii): employees' holiday travel
    EmployeeTravel,
    /// Clause (c): works contracts for immovable property
    WorksContract,
    /// Clause (d): goods and services used to build immovable property on one's own account
    OwnConstruction,
    /// Clause (fa): corporate social responsibility spending
    CorporateSocialResponsibility,
    /// Clause (g): personal consumption
    PersonalConsumption,
    /// Clause (h): goods lost, stolen, destroyed, written off, or given away
    LostOrGivenAway,
}

/// Whether the tax on a purchase line can be claimed as input tax credit
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItcEligibility {
    /// Used for taxable supplies in the business, and not blocked
    #[default]
    Eligible,
    /// Blocked by Section 17(5)
    Blocked(BlockedCredit),
    /// Not used in the business (Section 17(1))
    NotForBusiness,
    /// Used only to make exempt supplies (Section 17(2))
    ExemptSupplies,
}

impl ItcEligibility {
    /// Whether the tax can be claimed
    #[must_use]
    pub fn is_eligible(self) -> bool {
        self == Self::Eligible
    }
}

/// What becomes of a line's credit once its document's place of supply is taken into account
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItcStatus {
    /// It can be claimed
    Available,
    /// The line isn't eligible: see [`ItcEligibility`]
    Ineligible,
    /// It is the CGST and SGST of a state the recipient isn't registered in
    PlaceOfSupplyRestricted,
}

/// An amount of input tax credit, by tax
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItcAmount {
    /// Integrated tax
    pub igst: BigDecimal,
    /// Central tax
    pub cgst: BigDecimal,
    /// State or union territory tax
    pub sgst: BigDecimal,
}

impl From<&TaxBreakdown> for ItcAmount {
    fn from(breakdown: &TaxBreakdown) -> Self {
        Self {
            igst: breakdown.tax(IGST_CODE),
            cgst: breakdown.tax(CGST_CODE),
            sgst: breakdown.tax(SGST_CODE),
        }
    }
}

impl ItcAmount {
    /// The three taxes together
    #[must_use]
    pub fn total(&self) -> BigDecimal {
        &self.igst + &self.cgst + &self.sgst
    }

    /// Whether there is no credit at all
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.igst.is_zero() && self.cgst.is_zero() && self.sgst.is_zero()
    }

    /// `part` / `whole` of each tax, rounded to paise; nothing when `whole` is zero
    fn share(&self, part: &BigDecimal, whole: &BigDecimal) -> Self {
        if whole.is_zero() {
            return Self::default();
        }
        let of = |amount: &BigDecimal| round_money(&(amount * part / whole));
        Self {
            igst: of(&self.igst),
            cgst: of(&self.cgst),
            sgst: of(&self.sgst),
        }
    }

    /// Entries that take this credit out of the input tax accounts and hold it in `on_hold`, an
    /// asset account, until the supplier is paid
    ///
    /// # Errors
    ///
    /// [`PostingError::NothingToPost`] if the amount is zero, or [`PostingError::NoTaxAccount`]
    /// for a tax `accounts` names no input tax account for.
    pub fn reversal_entries(
        &self,
        accounts: &PurchaseAccounts,
        on_hold: impl Into<String>,
    ) -> Result<Vec<Entry>, PostingError> {
        self.on_hold_entries(accounts, on_hold.into(), EntryType::Debit)
    }

    /// Entries that claim this credit again from `on_hold` once the supplier is paid: the reverse
    /// of [`ItcAmount::reversal_entries`]
    ///
    /// # Errors
    ///
    /// As [`ItcAmount::reversal_entries`].
    pub fn reclaim_entries(
        &self,
        accounts: &PurchaseAccounts,
        on_hold: impl Into<String>,
    ) -> Result<Vec<Entry>, PostingError> {
        self.on_hold_entries(accounts, on_hold.into(), EntryType::Credit)
    }

    /// The total on `on_hold`'s `side`, against each tax's input account on the other
    fn on_hold_entries(
        &self,
        accounts: &PurchaseAccounts,
        on_hold: String,
        side: EntryType,
    ) -> Result<Vec<Entry>, PostingError> {
        let legs = [
            (IGST_CODE, &self.igst),
            (CGST_CODE, &self.cgst),
            (SGST_CODE, &self.sgst),
        ]
        .into_iter()
        .filter(|(_, amount)| !amount.is_zero())
        .map(|(code, amount)| (PurchaseLeg::InputTax(code.to_string()), amount.clone()))
        .collect();
        let taxes = legs_to_entries(
            legs,
            |leg| accounts.account_for(leg).map(str::to_string),
            |leg| match side {
                EntryType::Debit => leg.side().opposite(),
                EntryType::Credit => leg.side(),
            },
        )?;
        let held = Entry::new(on_hold, side, self.total(), Some(ON_HOLD_MEMO.to_string()));
        Ok(std::iter::once(held).chain(taxes).collect())
    }
}

/// Last day to claim the credit on a document dated `date` (Section 16(4)): 30 November after its
/// financial year, or the day that year's annual return was filed if that came first
///
/// # Example
///
/// ```
/// use accounting_core::gst::purchases::itc_deadline;
/// use chrono::NaiveDate;
///
/// let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
/// assert_eq!(itc_deadline(date(2026, 3, 31), None), date(2026, 11, 30));
/// let filed = Some(date(2026, 9, 15));
/// assert_eq!(itc_deadline(date(2026, 3, 31), filed), date(2026, 9, 15));
/// ```
#[must_use]
pub fn itc_deadline(date: NaiveDate, annual_return_filed: Option<NaiveDate>) -> NaiveDate {
    let deadline = november_after_year_of(date);
    annual_return_filed.map_or(deadline, |filed| filed.min(deadline))
}

/// Credit to reverse on `bill` as of `as_of` because its supplier hasn't been paid in full (Rule
/// 37), or `None` when nothing is due
///
/// The reversal is due after [`UNPAID_REVERSAL_DAYS`] from the bill's date, in proportion to the
/// unpaid part. `settled` is what has come off the bill: payments, and the value of debit notes,
/// whose credit is already reversed. A reverse-charge bill is exempt. The interest due on the
/// reversal is not worked out.
///
/// The amount is what should stand reversed on `as_of`: take off what earlier periods reversed.
///
/// # Errors
///
/// Any error from pricing the bill.
pub fn unpaid_reversal(
    bill: &GstBill,
    settled: &BigDecimal,
    as_of: NaiveDate,
) -> Result<Option<ItcAmount>, DocumentError> {
    let in_time = bill
        .date
        .checked_add_days(Days::new(UNPAID_REVERSAL_DAYS))
        .is_none_or(|last_day| as_of <= last_day);
    if bill.reverse_charge || in_time {
        return Ok(None);
    }
    let payable = bill.amount_payable()?;
    let unpaid = (&payable - settled).min(payable.clone());
    if !unpaid.is_positive() {
        return Ok(None);
    }
    let reversal = bill.claimable_itc()?.share(&unpaid, &payable);
    Ok((!reversal.is_zero()).then_some(reversal))
}
