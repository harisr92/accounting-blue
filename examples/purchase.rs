//! Buying under VAT: an order, a part delivery, the supplier's bill, a return and the payment
//!
//! Runs without any feature: purchases are country-neutral.

use accounting_core::utils::MemoryStorage;
use accounting_core::{
    match_bill, order_progress, patterns, AccountType, Bill, DebitNote, Entry, FlatRate,
    GoodsReceipt, Ledger, LineItem, MatchTolerance, PurchaseAccounts, PurchaseLine, PurchaseOrder,
    ReceiptLine, TransactionBuilder,
};
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

/// Record `entries` as one transaction
async fn post(
    ledger: &mut Ledger<MemoryStorage>,
    id: &str,
    date: NaiveDate,
    entries: Vec<Entry>,
) -> Result<(), Box<dyn std::error::Error>> {
    let transaction = entries
        .into_iter()
        .fold(
            TransactionBuilder::new(id, date, id),
            TransactionBuilder::entry,
        )
        .build()?;
    ledger.record_transaction(transaction).await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("📦 Accounting Core - Purchases Example\n");

    let mut ledger = Ledger::new(MemoryStorage::new());
    let chart = [
        ("1000", "Bank", AccountType::Asset),
        ("1400", "VAT Input", AccountType::Asset),
        ("2000", "Accounts Payable", AccountType::Liability),
        ("6500", "Office Supplies", AccountType::Expense),
    ];
    for (id, name, account_type) in chart {
        ledger.create_account(id, name, account_type, None).await?;
    }

    let date = |day| NaiveDate::from_ymd_opt(2025, 3, day).ok_or("bad date");
    let chairs = |quantity: i32| {
        LineItem::new(
            "Office chair",
            BigDecimal::from(quantity),
            BigDecimal::from(150),
            BigDecimal::from(20),
        )
    };

    // An order posts nothing
    let order = PurchaseOrder::new(
        "PO-001",
        date(1)?,
        "Chairs Ltd",
        vec![chairs(10)?],
        FlatRate::new("VAT"),
    )?;

    // Six arrive, but the supplier bills for all ten
    let line = ReceiptLine::new(0, BigDecimal::from(6))?;
    let receipts = [GoodsReceipt::new(&order, "GR-001", date(5)?, vec![line])?];
    let bill = |number: &str, quantity| -> Result<_, Box<dyn std::error::Error>> {
        let line = PurchaseLine::from(chairs(quantity)?).for_order_line(0);
        let vat = FlatRate::new("VAT");
        Ok(Bill::new(number, date(6)?, "Chairs Ltd", vec![line], vat)?.for_order("PO-001"))
    };
    let tolerance = MatchTolerance::default();
    let report = match_bill(
        &order,
        Some(&receipts),
        &[],
        &bill("S-104", 10)?,
        &tolerance,
    )?;
    for issue in report.errors() {
        println!("❌ S-104: {issue}");
    }

    // The corrected bill matches, so it is posted
    let bill = bill("S-105", 6)?;
    let report = match_bill(&order, Some(&receipts), &[], &bill, &tolerance)?;
    println!("✅ S-105 matches: {}", report.is_compliant());
    let accounts = PurchaseAccounts::new("2000", "6500").with_input_tax("VAT", "1400");
    post(&mut ledger, "S-105", date(6)?, bill.to_entries(&accounts)?).await?;
    let progress = order_progress(&order, &receipts, std::slice::from_ref(&bill));
    println!("   Still to come: {}", progress[0].to_receive());

    // One chair goes back, and the rest is paid for
    let note = DebitNote::new(&bill, "DN-001", date(9)?, vec![chairs(1)?.into()])?;
    post(&mut ledger, "DN-001", date(9)?, note.to_entries(&accounts)?).await?;
    let owed = ledger.get_account_balance("2000", None).await?;
    let payment =
        patterns::create_supplier_payment("PAY-1", date(20)?, "S-105", "2000", "1000", owed)?;
    ledger.record_transaction(payment).await?;

    println!("\nBalances:");
    for (id, name, _) in chart {
        let balance = ledger.get_account_balance(id, None).await?;
        println!("  {name:<18} {balance}");
    }
    Ok(())
}
