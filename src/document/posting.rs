//! Ledger posting: the legs of a document's journal entry, and turning them into entries
//!
//! A document posts as one journal entry whose legs balance by construction: a breakdown's total
//! is its taxable value plus its tax. Each side of trade names its legs and accounts: see
//! [`sales::posting`](crate::sales::posting) and [`purchases::posting`](crate::purchases::posting).
//! [`legs_to_entries`] maps any [`Leg`]s onto accounts.

use crate::types::{Entry, EntryType};
use bigdecimal::BigDecimal;
use serde::{Deserialize, Serialize};
use std::fmt;

/// One leg of a document's journal entry, whichever side of trade the document is on
///
/// Its `Display` is the memo of the entry it becomes.
pub trait Leg: fmt::Display {
    /// Side of the main document's journal entry this leg posts to; a note correcting the
    /// document posts the opposite
    fn side(&self) -> EntryType;

    /// Code of the tax this leg is for; `None` for any other leg
    fn tax_code(&self) -> Option<&str>;
}

/// One leg of a sales document's journal entry
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PostingLeg {
    /// Debit: the total the customer owes
    Receivable,
    /// Credit: the taxable value earned as revenue
    Revenue,
    /// Credit: the output tax charged under this code, owed to the tax authority
    OutputTax(String),
}

impl PostingLeg {
    /// The leg for output tax charged under `code`
    pub fn output_tax(code: impl Into<String>) -> Self {
        Self::OutputTax(code.into())
    }

    /// Side of an invoice's journal entry this leg posts to; a credit note posts the opposite
    #[must_use]
    pub fn side(&self) -> EntryType {
        match self {
            Self::Receivable => EntryType::Debit,
            Self::Revenue | Self::OutputTax(_) => EntryType::Credit,
        }
    }
}

impl Leg for PostingLeg {
    fn side(&self) -> EntryType {
        PostingLeg::side(self)
    }

    fn tax_code(&self) -> Option<&str> {
        match self {
            Self::OutputTax(code) => Some(code),
            Self::Receivable | Self::Revenue => None,
        }
    }
}

impl fmt::Display for PostingLeg {
    /// The entry memo: `Receivable`, `Sales`, or the tax code followed by `output`, as in
    /// `VAT output`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Receivable => f.write_str("Receivable"),
            Self::Revenue => f.write_str("Sales"),
            Self::OutputTax(code) => write!(f, "{code} output"),
        }
    }
}

/// Why a breakdown could not be posted
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PostingError {
    /// The total is zero, so there is nothing to post
    #[error("total is zero, so there is nothing to post")]
    NothingToPost,
    /// The breakdown charges a tax that no account is named for
    #[error("no account is named for tax {code}")]
    NoTaxAccount {
        /// The tax code with no account
        code: String,
    },
    /// No account is named for a leg that is not a tax
    #[error("no account is named for {leg}")]
    NoAccount {
        /// The leg's memo
        leg: String,
    },
}

/// One entry per leg, on the account `account_for` names and the side `side` gives it, with the
/// leg as its memo
///
/// # Errors
///
/// [`PostingError::NothingToPost`] if there are no legs, or, for a leg `account_for` names no
/// account for, [`PostingError::NoTaxAccount`] if it is a tax and [`PostingError::NoAccount`] if not.
pub fn legs_to_entries<L: Leg, A: Into<String>>(
    legs: Vec<(L, BigDecimal)>,
    account_for: impl Fn(&L) -> Option<A>,
    side: impl Fn(&L) -> EntryType,
) -> Result<Vec<Entry>, PostingError> {
    if legs.is_empty() {
        return Err(PostingError::NothingToPost);
    }
    legs.into_iter()
        .map(|(leg, amount)| {
            let account = account_for(&leg).ok_or_else(|| missing_account(&leg))?;
            Ok(Entry::new(
                account,
                side(&leg),
                amount,
                Some(leg.to_string()),
            ))
        })
        .collect()
}

/// The error for a leg that has no account
fn missing_account(leg: &impl Leg) -> PostingError {
    match leg.tax_code() {
        Some(code) => PostingError::NoTaxAccount {
            code: code.to_string(),
        },
        None => PostingError::NoAccount {
            leg: leg.to_string(),
        },
    }
}

/// `entries` with those on the same account and side added together, in the order each first
/// appears, keeping the first memo
///
/// [`validate_unique_entries`](crate::utils::validation::validate_unique_entries) refuses a
/// transaction that posts to one account twice on the same side.
#[must_use]
pub fn merge_entries(entries: Vec<Entry>) -> Vec<Entry> {
    entries
        .into_iter()
        .fold(Vec::new(), |mut merged: Vec<Entry>, entry| {
            match merged
                .iter_mut()
                .find(|e| e.account_id == entry.account_id && e.entry_type == entry.entry_type)
            {
                Some(existing) => existing.amount += entry.amount,
                None => merged.push(entry),
            }
            merged
        })
}
