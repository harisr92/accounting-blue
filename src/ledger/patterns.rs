//! Ready-made transactions for common business events

use bigdecimal::BigDecimal;
use chrono::NaiveDate;

use crate::error::LedgerResult;
use crate::ledger::builder::TransactionBuilder;
use crate::types::Transaction;

/// Parameters for creating an invoice with sales tax (GST, VAT, ...)
#[derive(Debug, Clone)]
pub struct InvoiceWithTaxParams {
    /// Transaction id
    pub id: String,
    /// Transaction date
    pub date: NaiveDate,
    /// Transaction description
    pub description: String,
    /// Account debited with the total (cash or receivables)
    pub receivables_account_id: String,
    /// Account credited with the base amount
    pub revenue_account_id: String,
    /// Account credited with the tax
    pub tax_payable_account_id: String,
    /// Amount before tax
    pub base_amount: BigDecimal,
    /// Tax charged
    pub tax_amount: BigDecimal,
}

/// Parameters for creating a bill payment with recoverable tax (GST input credit, VAT, ...)
#[derive(Debug, Clone)]
pub struct BillPaymentWithTaxParams {
    /// Transaction id
    pub id: String,
    /// Transaction date
    pub date: NaiveDate,
    /// Transaction description
    pub description: String,
    /// Account debited with the base amount
    pub expense_account_id: String,
    /// Account debited with the recoverable tax
    pub tax_recoverable_account_id: String,
    /// Account credited with the total (cash or payables)
    pub cash_or_payables_account_id: String,
    /// Amount before tax
    pub base_amount: BigDecimal,
    /// Tax paid
    pub tax_amount: BigDecimal,
}

/// One side of a two-entry transaction
struct Leg {
    account_id: String,
    memo: Option<&'static str>,
}

impl Leg {
    fn plain(account_id: impl Into<String>) -> Self {
        Self {
            account_id: account_id.into(),
            memo: None,
        }
    }

    fn with_memo(account_id: impl Into<String>, memo: &'static str) -> Self {
        Self {
            account_id: account_id.into(),
            memo: Some(memo),
        }
    }
}

/// Move `amount` from the credit leg to the debit leg
fn transfer(
    id: impl Into<String>,
    date: NaiveDate,
    description: impl Into<String>,
    debit: Leg,
    credit: Leg,
    amount: BigDecimal,
) -> LedgerResult<Transaction> {
    TransactionBuilder::new(id, date, description)
        .debit(debit.account_id, amount.clone(), debit.memo.map(Into::into))
        .credit(credit.account_id, amount, credit.memo.map(Into::into))
        .build()
}

/// Create a simple payment transaction (debit expense, credit cash)
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_expense_payment(
    id: impl Into<String>,
    date: NaiveDate,
    description: impl Into<String>,
    expense_account_id: impl Into<String>,
    cash_account_id: impl Into<String>,
    amount: BigDecimal,
) -> LedgerResult<Transaction> {
    let debit = Leg::plain(expense_account_id);
    let credit = Leg::plain(cash_account_id);
    transfer(id, date, description, debit, credit, amount)
}

/// Create a payment to a supplier (debit accounts payable, credit bank)
///
/// It settles what a [`purchases::Bill`](crate::purchases::Bill) posted to the payable.
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_supplier_payment(
    id: impl Into<String>,
    date: NaiveDate,
    description: impl Into<String>,
    payable_account_id: impl Into<String>,
    bank_account_id: impl Into<String>,
    amount: BigDecimal,
) -> LedgerResult<Transaction> {
    let debit = Leg::with_memo(payable_account_id, "Payable settled");
    let credit = Leg::with_memo(bank_account_id, "Paid to supplier");
    transfer(id, date, description, debit, credit, amount)
}

/// Create a sales transaction (debit cash/receivables, credit revenue)
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_sales_transaction(
    id: impl Into<String>,
    date: NaiveDate,
    description: impl Into<String>,
    cash_or_receivables_account_id: impl Into<String>,
    revenue_account_id: impl Into<String>,
    amount: BigDecimal,
) -> LedgerResult<Transaction> {
    let debit = Leg::plain(cash_or_receivables_account_id);
    let credit = Leg::plain(revenue_account_id);
    transfer(id, date, description, debit, credit, amount)
}

/// Create an asset purchase transaction (debit asset, credit cash/payables)
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_asset_purchase(
    id: impl Into<String>,
    date: NaiveDate,
    description: impl Into<String>,
    asset_account_id: impl Into<String>,
    cash_or_payables_account_id: impl Into<String>,
    amount: BigDecimal,
) -> LedgerResult<Transaction> {
    let debit = Leg::plain(asset_account_id);
    let credit = Leg::plain(cash_or_payables_account_id);
    transfer(id, date, description, debit, credit, amount)
}

/// Create a loan transaction (debit cash, credit loan payable)
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_loan_received(
    id: impl Into<String>,
    date: NaiveDate,
    description: impl Into<String>,
    cash_account_id: impl Into<String>,
    loan_payable_account_id: impl Into<String>,
    amount: BigDecimal,
) -> LedgerResult<Transaction> {
    let debit = Leg::with_memo(cash_account_id, "Cash received from loan");
    let credit = Leg::with_memo(loan_payable_account_id, "Loan payable");
    transfer(id, date, description, debit, credit, amount)
}

/// Create owner investment transaction (debit cash, credit equity)
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_owner_investment(
    id: impl Into<String>,
    date: NaiveDate,
    description: impl Into<String>,
    cash_account_id: impl Into<String>,
    equity_account_id: impl Into<String>,
    amount: BigDecimal,
) -> LedgerResult<Transaction> {
    let debit = Leg::with_memo(cash_account_id, "Cash invested by owner");
    let credit = Leg::with_memo(equity_account_id, "Owner's equity contribution");
    transfer(id, date, description, debit, credit, amount)
}

/// Create an invoice with tax (debit the total, credit revenue and tax payable)
///
/// Use this when the tax is already worked out. To price lines, take discounts and work out the
/// tax under a regime, build a [`sales::Invoice`](crate::sales::Invoice) and post it with
/// [`Invoice::to_entries`](crate::sales::Invoice::to_entries).
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_invoice_with_tax(params: InvoiceWithTaxParams) -> LedgerResult<Transaction> {
    let total_amount = &params.base_amount + &params.tax_amount;

    TransactionBuilder::new(params.id, params.date, params.description)
        .debit(
            params.receivables_account_id,
            total_amount,
            Some("Total including tax".to_string()),
        )
        .credit(
            params.revenue_account_id,
            params.base_amount,
            Some("Revenue amount".to_string()),
        )
        .credit(
            params.tax_payable_account_id,
            params.tax_amount,
            Some("Tax payable".to_string()),
        )
        .build()
}

/// Create a bill payment with tax (debit expense and tax recoverable, credit the total)
///
/// Use this for a small expense paid at once, when the tax is already worked out. To record what a
/// supplier billed, with several lines, a due date or a later return, build a
/// [`purchases::Bill`](crate::purchases::Bill) and post it with
/// [`Bill::to_entries`](crate::purchases::Bill::to_entries).
///
/// # Errors
///
/// Any double-entry rule from [`Transaction::validate`], e.g. a non-positive amount.
pub fn create_bill_payment_with_tax(params: BillPaymentWithTaxParams) -> LedgerResult<Transaction> {
    let total_amount = &params.base_amount + &params.tax_amount;

    TransactionBuilder::new(params.id, params.date, params.description)
        .debit(
            params.expense_account_id,
            params.base_amount,
            Some("Expense amount".to_string()),
        )
        .debit(
            params.tax_recoverable_account_id,
            params.tax_amount,
            Some("Tax recoverable".to_string()),
        )
        .credit(
            params.cash_or_payables_account_id,
            total_amount,
            Some("Total payment".to_string()),
        )
        .build()
}
