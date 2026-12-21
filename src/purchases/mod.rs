//! The purchase side: orders placed with suppliers, goods received, bills and debit notes
//!
//! A [`PurchaseOrder`] commits to buy and a [`GoodsReceipt`] records what arrived; neither posts
//! to the ledger. A [`Bill`] is what the supplier charges: it debits each line's cost and the
//! recoverable input tax, and credits the payable. A [`DebitNote`] takes back part of a bill, for
//! goods returned or an amount over-billed, and posts the reverse.
//!
//! [`match_bill`] compares a bill with its order and receipts before it is approved, and
//! [`order_progress`] says how much of each order line has been received and billed. Both are
//! worked out from the documents, so an order has no stored status.

pub mod bill;
pub mod debit_note;
pub mod line;
pub mod matching;
pub mod order;
pub mod posting;
pub mod receipt;

pub use bill::Bill;
pub use debit_note::{DebitNote, OriginalBill};
pub use line::{CostedLine, PurchaseLine};
pub use matching::{
    match_bill, order_progress, same_bill, LineProgress, MatchIssue, MatchTolerance, SupplierBill,
};
pub use order::PurchaseOrder;
pub use posting::{
    check_stated_total, purchase_entries, purchase_legs, PostedLine, PurchaseAccounts, PurchaseLeg,
    PurchasePosting, MAX_ROUND_OFF,
};
pub use receipt::{GoodsReceipt, ReceiptLine};

#[cfg(test)]
mod tests;
