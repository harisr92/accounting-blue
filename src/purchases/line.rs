//! Lines of a supplier's bill: what was bought, and which account bears its cost
//!
//! One bill often mixes stock, expenses and equipment, so each [`PurchaseLine`] can name its own
//! account. It can also name the order line it bills, which is what
//! [`match_bill`](crate::purchases::match_bill) compares it with.

use crate::document::discount::Discount;
use crate::document::line::{DocumentLine, LineItem};
use bigdecimal::BigDecimal;
use serde::{Deserialize, Serialize};

/// A document line that is a cost to the buyer
pub trait CostedLine: DocumentLine {
    /// Account that bears the cost; `None` for the default in
    /// [`PurchaseAccounts`](crate::purchases::PurchaseAccounts)
    fn cost_account(&self) -> Option<&str>;

    /// Position, from 0, of the order line this bills; `None` when it wasn't ordered
    fn order_line(&self) -> Option<usize>;
}

/// A line of a bill or debit note: a [`LineItem`], the account that bears its cost, the order
/// line it bills and whether its tax can be recovered
///
/// A plain [`LineItem`] converts into one with the default account and recoverable tax.
///
/// # Example
///
/// ```
/// use accounting_core::document::LineItem;
/// use accounting_core::purchases::{CostedLine, PurchaseLine};
/// use bigdecimal::BigDecimal;
///
/// # fn main() -> Result<(), accounting_core::Error> {
/// let laptop = LineItem::new("Laptop", BigDecimal::from(1), BigDecimal::from(900),
///     BigDecimal::from(20))?;
/// let line = PurchaseLine::from(laptop).with_account("equipment").for_order_line(0);
/// assert_eq!(line.cost_account(), Some("equipment"));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurchaseLine {
    /// What was bought, how many, at what price and tax rate
    pub item: LineItem,
    /// Account that bears the cost; the default account when unset
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Position, from 0, of the order line this bills
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_line: Option<usize>,
    /// Whether the tax is recoverable input tax; when not, it is part of the cost
    #[serde(default = "recoverable_by_default")]
    pub tax_recoverable: bool,
}

/// Tax is recoverable unless a line says otherwise
fn recoverable_by_default() -> bool {
    true
}

impl PurchaseLine {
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

    /// The line with its tax not recoverable, so it is added to the cost
    #[must_use]
    pub fn without_tax_recovery(self) -> Self {
        Self {
            tax_recoverable: false,
            ..self
        }
    }
}

impl From<LineItem> for PurchaseLine {
    fn from(item: LineItem) -> Self {
        Self {
            item,
            account: None,
            order_line: None,
            tax_recoverable: true,
        }
    }
}

impl DocumentLine for PurchaseLine {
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

impl CostedLine for PurchaseLine {
    fn cost_account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    fn order_line(&self) -> Option<usize> {
        self.order_line
    }
}
