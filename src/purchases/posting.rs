//! Posting purchase documents: a bill debits costs and input tax and credits the payable
//!
//! [`purchase_legs`] turns a [`PurchasePosting`], a document's priced lines with where each cost
//! goes, into the legs of its journal entry, and [`purchase_entries`] maps them onto the accounts
//! named in [`PurchaseAccounts`]. A debit note posts the same legs on the opposite sides.
//!
//! Tax that can't be recovered is part of a line's cost. When the buyer rather than the supplier
//! owes the tax to the authority (a reverse charge), the payable leaves the tax out and it is
//! credited to a self-assessed tax account instead.

use crate::document::error::DocumentError;
use crate::document::posting::{legs_to_entries, merge_entries, Leg, PostingError};
use crate::document::tax::TaxBreakdown;
use crate::types::{Entry, EntryType};
use bigdecimal::{BigDecimal, Signed, Zero};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Most a supplier's stated total may differ from the lines' total, in the currency's major unit
pub const MAX_ROUND_OFF: u32 = 1;

/// One leg of a purchase document's journal entry
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PurchaseLeg {
    /// Credit: the total owed to the supplier
    Payable,
    /// Debit: cost borne by this account, or by the default account
    Cost(Option<String>),
    /// Debit: recoverable input tax charged under this code
    InputTax(String),
    /// Credit: tax under this code the buyer owes the authority itself, under a reverse charge
    SelfAssessedTax(String),
    /// The supplier's rounding of its total, on the side of a bill's entry that balances it
    RoundOff(EntryType),
}

impl Leg for PurchaseLeg {
    fn side(&self) -> EntryType {
        match self {
            Self::Payable | Self::SelfAssessedTax(_) => EntryType::Credit,
            Self::Cost(_) | Self::InputTax(_) => EntryType::Debit,
            Self::RoundOff(side) => *side,
        }
    }

    fn tax_code(&self) -> Option<&str> {
        match self {
            Self::InputTax(code) | Self::SelfAssessedTax(code) => Some(code),
            Self::Payable | Self::Cost(_) | Self::RoundOff(_) => None,
        }
    }
}

impl fmt::Display for PurchaseLeg {
    /// The entry memo: `Payable`, `Purchases`, `Round off`, or the tax code followed by `input`
    /// or `self-assessed`, as in `VAT input`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Payable => f.write_str("Payable"),
            Self::Cost(_) => f.write_str("Purchases"),
            Self::InputTax(code) => write!(f, "{code} input"),
            Self::SelfAssessedTax(code) => write!(f, "{code} self-assessed"),
            Self::RoundOff(_) => f.write_str("Round off"),
        }
    }
}

/// Accounts a purchase document posts to
///
/// # Example
///
/// ```
/// use accounting_core::purchases::{PurchaseAccounts, PurchaseLeg};
///
/// let accounts = PurchaseAccounts::new("payable", "purchases").with_input_tax("VAT", "vat-input");
/// let cost = PurchaseLeg::Cost(Some("equipment".to_string()));
/// assert_eq!(accounts.account_for(&cost), Some("equipment"));
/// assert_eq!(accounts.account_for(&PurchaseLeg::Cost(None)), Some("purchases"));
/// assert_eq!(accounts.account_for(&PurchaseLeg::InputTax("GST".to_string())), None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseAccounts {
    /// Credited with the total owed (accounts payable or cash)
    pub payable: String,
    /// Debited with the cost of lines that name no account of their own
    pub cost: String,
    /// Debited with each recoverable input tax, by tax code
    #[serde(default)]
    pub input_tax: BTreeMap<String, String>,
    /// Credited with each tax the buyer owes itself under a reverse charge, by tax code
    #[serde(default)]
    pub self_assessed_tax: BTreeMap<String, String>,
    /// Takes the difference when a supplier rounds its total
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_off: Option<String>,
}

impl PurchaseAccounts {
    /// Accounts for the payable and cost legs, with no tax or round-off accounts yet
    pub fn new(payable: impl Into<String>, cost: impl Into<String>) -> Self {
        Self {
            payable: payable.into(),
            cost: cost.into(),
            input_tax: BTreeMap::new(),
            self_assessed_tax: BTreeMap::new(),
            round_off: None,
        }
    }

    /// These accounts with input tax charged under `code` debited to `account`
    #[must_use]
    pub fn with_input_tax(self, code: impl Into<String>, account: impl Into<String>) -> Self {
        let mut input_tax = self.input_tax;
        input_tax.insert(code.into(), account.into());
        Self { input_tax, ..self }
    }

    /// These accounts with reverse-charge tax owed under `code` credited to `account`
    #[must_use]
    pub fn with_self_assessed_tax(
        self,
        code: impl Into<String>,
        account: impl Into<String>,
    ) -> Self {
        let mut self_assessed_tax = self.self_assessed_tax;
        self_assessed_tax.insert(code.into(), account.into());
        Self {
            self_assessed_tax,
            ..self
        }
    }

    /// These accounts with suppliers' rounding posted to `account`
    #[must_use]
    pub fn with_round_off(self, account: impl Into<String>) -> Self {
        Self {
            round_off: Some(account.into()),
            ..self
        }
    }

    /// Account id `leg` posts to; `None` for a tax or a round-off with no account
    #[must_use]
    pub fn account_for<'a>(&'a self, leg: &'a PurchaseLeg) -> Option<&'a str> {
        match leg {
            PurchaseLeg::Payable => Some(&self.payable),
            PurchaseLeg::Cost(account) => Some(account.as_deref().unwrap_or(&self.cost)),
            PurchaseLeg::InputTax(code) => self.input_tax.get(code).map(String::as_str),
            PurchaseLeg::SelfAssessedTax(code) => {
                self.self_assessed_tax.get(code).map(String::as_str)
            }
            PurchaseLeg::RoundOff(_) => self.round_off.as_deref(),
        }
    }
}

/// A priced line of a purchase document and where its cost goes
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedLine {
    /// Account that bears the cost; `None` for the default
    pub account: Option<String>,
    /// Whether the tax is recoverable; when not, it is part of the cost
    pub tax_recoverable: bool,
    /// The line's taxable value and tax
    pub breakdown: TaxBreakdown,
}

/// What a purchase document posts: its lines, the total its supplier states, and who owes the tax
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurchasePosting {
    /// The document's priced lines
    pub lines: Vec<PostedLine>,
    /// Total the supplier states, when it rounds
    pub stated_total: Option<BigDecimal>,
    /// Whether the buyer owes the tax to the authority itself, so it isn't owed to the supplier
    pub self_assessed: bool,
}

impl PurchasePosting {
    /// What the lines come to for the supplier, before any rounding: tax included, unless the
    /// buyer owes the tax itself
    #[must_use]
    pub fn lines_total(&self) -> BigDecimal {
        self.lines
            .iter()
            .map(|line| {
                if self.self_assessed {
                    &line.breakdown.taxable_value
                } else {
                    &line.breakdown.total
                }
            })
            .sum()
    }
}

/// Check a supplier's `stated` total is the `computed` one but for rounding
///
/// # Errors
///
/// [`DocumentError::StatedTotalMismatch`] if it is negative or more than [`MAX_ROUND_OFF`] away.
pub fn check_stated_total(stated: &BigDecimal, computed: &BigDecimal) -> Result<(), DocumentError> {
    if stated.is_negative() || (stated - computed).abs() > MAX_ROUND_OFF {
        Err(DocumentError::StatedTotalMismatch {
            stated: stated.clone(),
            computed: computed.clone(),
        })
    } else {
        Ok(())
    }
}

/// Legs of a bill's journal entry, payable first, leaving out those with a zero amount
///
/// The legs balance: whatever the stated total adds to or takes off the lines' total is the
/// round-off leg.
#[must_use]
pub fn purchase_legs(posting: &PurchasePosting) -> Vec<(PurchaseLeg, BigDecimal)> {
    let computed = posting.lines_total();
    let payable = posting.stated_total.as_ref().unwrap_or(&computed).clone();
    let round_off = &payable - &computed;
    let round_off_side = if round_off.is_negative() {
        EntryType::Credit
    } else {
        EntryType::Debit
    };
    let costs = posting.lines.iter().map(|line| {
        let cost = if line.tax_recoverable {
            &line.breakdown.taxable_value
        } else {
            &line.breakdown.total
        };
        (PurchaseLeg::Cost(line.account.clone()), cost.clone())
    });
    let input_tax = tax_legs(
        posting.lines.iter().filter(|line| line.tax_recoverable),
        PurchaseLeg::InputTax,
    );
    let self_assessed = tax_legs(
        posting.lines.iter().filter(|_| posting.self_assessed),
        PurchaseLeg::SelfAssessedTax,
    );
    std::iter::once((PurchaseLeg::Payable, payable))
        .chain(costs)
        .chain(input_tax)
        .chain(self_assessed)
        .chain(std::iter::once((
            PurchaseLeg::RoundOff(round_off_side),
            round_off.abs(),
        )))
        .filter(|(_, amount)| !amount.is_zero())
        .collect()
}

/// One leg per tax code on `lines`, with the tax summed across them
fn tax_legs<'a>(
    lines: impl Iterator<Item = &'a PostedLine>,
    leg: impl Fn(String) -> PurchaseLeg,
) -> Vec<(PurchaseLeg, BigDecimal)> {
    lines
        .map(|line| &line.breakdown)
        .sum::<TaxBreakdown>()
        .components
        .into_iter()
        .map(|component| (leg(component.code), component.amount))
        .collect()
}

/// The entries for `posting`'s legs, each on the side `side` gives it, with one entry per account
/// and side
///
/// Pass [`Leg::side`] for a bill, or the opposite side for a debit note.
///
/// # Errors
///
/// [`PostingError::NothingToPost`] if every leg is zero, [`PostingError::NoTaxAccount`] for a tax
/// `accounts` names no account for, or [`PostingError::NoAccount`] for a round-off without one.
pub fn purchase_entries(
    posting: &PurchasePosting,
    accounts: &PurchaseAccounts,
    side: impl Fn(&PurchaseLeg) -> EntryType,
) -> Result<Vec<Entry>, PostingError> {
    legs_to_entries(
        purchase_legs(posting),
        |leg| accounts.account_for(leg).map(str::to_string),
        side,
    )
    .map(merge_entries)
}
