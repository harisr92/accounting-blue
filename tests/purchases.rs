//! The buying process under a VAT regime, from order to payment, through the `Ledger`, with no
//! features

use accounting_core::utils::validation::{DefaultAccountValidator, EnhancedTransactionValidator};
use accounting_core::{
    match_bill, order_progress, patterns, utils::MemoryStorage, AccountType, Bill, DebitNote,
    Entry, FlatRate, GoodsReceipt, Ledger, LineItem, MatchTolerance, PurchaseAccounts,
    PurchaseLine, PurchaseOrder, ReceiptLine, TransactionBuilder,
};
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 3, day).unwrap()
}

fn item(name: &str, quantity: i32, price: i32) -> LineItem {
    LineItem::new(
        name,
        BigDecimal::from(quantity),
        BigDecimal::from(price),
        BigDecimal::from(20),
    )
    .unwrap()
}

/// Books that refuse two entries on one account and side
async fn books() -> Ledger<MemoryStorage> {
    let mut ledger = Ledger::with_validators(
        MemoryStorage::new(),
        Box::new(DefaultAccountValidator),
        Box::new(EnhancedTransactionValidator),
    );
    for (id, account_type) in [
        ("bank", AccountType::Asset),
        ("vat_input", AccountType::Asset),
        ("equipment", AccountType::Asset),
        ("payable", AccountType::Liability),
        ("supplies", AccountType::Expense),
    ] {
        ledger
            .create_account(id, id, account_type, None)
            .await
            .unwrap();
    }
    ledger
}

async fn post(ledger: &mut Ledger<MemoryStorage>, id: &str, day: u32, entries: Vec<Entry>) {
    let transaction = entries
        .into_iter()
        .fold(
            TransactionBuilder::new(id, date(day), id),
            TransactionBuilder::entry,
        )
        .build()
        .unwrap();
    ledger.record_transaction(transaction).await.unwrap();
}

#[tokio::test]
async fn test_order_to_payment_leaves_only_the_goods_kept() {
    let vat = || FlatRate::new("VAT");
    let order = PurchaseOrder::new(
        "PO-1",
        date(1),
        "Office Ltd",
        vec![
            item("Paper", 10, 10),
            item("Printer", 1, 500),
            item("Toner", 2, 50),
        ],
        vat(),
    )
    .unwrap();

    // One box of paper arrives damaged
    let arrived = |line, quantity| ReceiptLine::new(line, BigDecimal::from(quantity)).unwrap();
    let paper = arrived(0, 10).with_rejected(BigDecimal::from(1)).unwrap();
    let receipts = [GoodsReceipt::new(
        &order,
        "GR-1",
        date(3),
        vec![paper, arrived(1, 1), arrived(2, 2)],
    )
    .unwrap()];

    let bill = |number, paper| {
        Bill::new(
            number,
            date(4),
            "Office Ltd",
            vec![
                PurchaseLine::from(item("Paper", paper, 10)).for_order_line(0),
                PurchaseLine::from(item("Printer", 1, 500))
                    .for_order_line(1)
                    .with_account("equipment"),
                PurchaseLine::from(item("Toner", 2, 50)).for_order_line(2),
            ],
            vat(),
        )
        .unwrap()
        .for_order("PO-1")
    };
    let matched = |bill: &Bill<_>| {
        match_bill(
            &order,
            Some(&receipts),
            &[],
            bill,
            &MatchTolerance::default(),
        )
        .unwrap()
    };
    assert!(!matched(&bill("S-1", 10)).is_compliant());
    let bill = bill("S-1A", 9);
    assert!(matched(&bill).issues().is_empty());
    let progress = order_progress(&order, &receipts, std::slice::from_ref(&bill));
    assert_eq!(progress[0].to_receive(), BigDecimal::from(1));

    let accounts = PurchaseAccounts::new("payable", "supplies").with_input_tax("VAT", "vat_input");
    let mut ledger = books().await;
    post(&mut ledger, "S-1A", 4, bill.to_entries(&accounts).unwrap()).await;

    // A toner goes back, then the rest is paid: 690 + 138 VAT, less 50 + 10 VAT
    let toner = PurchaseLine::from(item("Toner", 1, 50));
    let note = DebitNote::new(&bill, "DN-1", date(6), vec![toner]).unwrap();
    post(&mut ledger, "DN-1", 6, note.to_entries(&accounts).unwrap()).await;
    let payment = patterns::create_supplier_payment(
        "PAY-1",
        date(20),
        "Office Ltd S-1A",
        "payable",
        "bank",
        BigDecimal::from(768),
    )
    .unwrap();
    ledger.record_transaction(payment).await.unwrap();

    for (account, expected) in [
        ("payable", 0),
        ("supplies", 140),
        ("equipment", 500),
        ("vat_input", 128),
        ("bank", -768),
    ] {
        assert_eq!(
            ledger.get_account_balance(account, None).await.unwrap(),
            BigDecimal::from(expected),
            "{account}"
        );
    }
    assert!(
        ledger
            .get_trial_balance(date(31))
            .await
            .unwrap()
            .is_balanced
    );
    assert!(ledger.validate_integrity(date(31)).await.unwrap().is_valid);
}
