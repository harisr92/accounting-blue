//! GST purchases from bill to credit reversal, through the `Ledger`
#![cfg(feature = "india")]

use accounting_core::gst::purchases::{
    gst_purchase_accounts, unpaid_reversal, with_gst_reverse_charge, BlockedCredit,
};
use accounting_core::utils::validation::{DefaultAccountValidator, EnhancedTransactionValidator};
use accounting_core::{
    patterns, utils::MemoryStorage, AccountType, Entry, GstBill, GstBillLine, GstLineItem,
    GstPurchaseDebitNote, Gstin, ItcEligibility, Ledger, SellerRegistration, StateCode,
    TransactionBuilder,
};
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn line(hsn: &str, value: i32, rate: i32) -> GstBillLine {
    GstLineItem::new(
        hsn,
        "Goods or services",
        BigDecimal::from(1),
        BigDecimal::from(value),
        BigDecimal::from(rate),
    )
    .unwrap()
    .into()
}

async fn books() -> Ledger<MemoryStorage> {
    let mut ledger = Ledger::with_validators(
        MemoryStorage::new(),
        Box::new(DefaultAccountValidator),
        Box::new(EnhancedTransactionValidator),
    );
    for (id, account_type) in [
        ("bank", AccountType::Asset),
        ("cgst_input", AccountType::Asset),
        ("sgst_input", AccountType::Asset),
        ("igst_input", AccountType::Asset),
        ("itc_on_hold", AccountType::Asset),
        ("payable", AccountType::Liability),
        ("cgst_rcm", AccountType::Liability),
        ("sgst_rcm", AccountType::Liability),
        ("igst_rcm", AccountType::Liability),
        ("supplies", AccountType::Expense),
        ("welfare", AccountType::Expense),
    ] {
        ledger
            .create_account(id, id, account_type, None)
            .await
            .unwrap();
    }
    ledger
}

async fn post(ledger: &mut Ledger<MemoryStorage>, id: &str, on: NaiveDate, entries: Vec<Entry>) {
    let transaction = entries
        .into_iter()
        .fold(
            TransactionBuilder::new(id, on, id),
            TransactionBuilder::entry,
        )
        .build()
        .unwrap();
    ledger.record_transaction(transaction).await.unwrap();
}

#[tokio::test]
async fn test_bill_return_reverse_charge_and_unpaid_reversal_post_to_the_right_accounts() {
    let us = || Gstin::parse("27AAPFU0939F2ZU").unwrap();
    let accounts = with_gst_reverse_charge(
        gst_purchase_accounts(
            "payable",
            "supplies",
            "cgst_input",
            "sgst_input",
            "igst_input",
        ),
        "cgst_rcm",
        "sgst_rcm",
        "igst_rcm",
    );
    let mut ledger = books().await;

    // 1,000 of paper with credit and 200 of catering without: 1,180 + 210 owed
    let billed_on = date(2025, 11, 15);
    let lunch = line("996331", 200, 5)
        .with_account("welfare")
        .with_itc(ItcEligibility::Blocked(BlockedCredit::FoodHealthAndHire));
    let supplier = Gstin::parse("27AAPFU0939F1ZV").unwrap();
    let paper = line("4802", 1000, 18);
    let bill = GstBill::new(
        "S/1",
        billed_on,
        "Traders",
        supplier,
        us(),
        vec![paper, lunch],
    )
    .unwrap();
    post(
        &mut ledger,
        "S-1",
        billed_on,
        bill.to_entries(&accounts).unwrap(),
    )
    .await;

    // Paper worth 100 goes back
    let returned_on = date(2025, 11, 20);
    let note =
        GstPurchaseDebitNote::new(&bill, "DN/1", returned_on, vec![line("4802", 100, 18)]).unwrap();
    post(
        &mut ledger,
        "DN-1",
        returned_on,
        note.to_entries(&accounts).unwrap(),
    )
    .await;

    // Services from an unregistered supplier under reverse charge
    let unregistered = SellerRegistration::Unregistered {
        state: StateCode::parse("27").unwrap(),
    };
    let service = vec![line("998314", 500, 18)];
    let rcm = GstBill::new("7", billed_on, "Freelancer", unregistered, us(), service)
        .unwrap()
        .under_reverse_charge();
    post(
        &mut ledger,
        "RCM-7",
        billed_on,
        rcm.to_entries(&accounts).unwrap(),
    )
    .await;
    let paid = patterns::create_supplier_payment(
        "PAY-7",
        billed_on,
        "Freelancer",
        "payable",
        "bank",
        BigDecimal::from(500),
    );
    ledger.record_transaction(paid.unwrap()).await.unwrap();

    // Nothing is paid on S/1 but the note's 118, so after 180 days most of its credit is on hold
    let reversed_on = date(2026, 5, 31);
    let reversal = unpaid_reversal(&bill, &BigDecimal::from(118), reversed_on)
        .unwrap()
        .unwrap();
    let entries = reversal.reversal_entries(&accounts, "itc_on_hold").unwrap();
    post(&mut ledger, "R37", reversed_on, entries).await;

    // 90 a side × 1,272 / 1,390 unpaid
    let decimal = |value: &str| value.parse::<BigDecimal>().unwrap();
    assert_eq!(reversal.cgst, decimal("82.36"));
    for (account, expected) in [
        ("payable", "1272"),
        ("supplies", "1400"),
        ("welfare", "210"),
        ("cgst_input", "43.64"), // 90 - 9 + 45 - 82.36
        ("sgst_input", "43.64"),
        ("igst_input", "0"),
        ("cgst_rcm", "45"),
        ("sgst_rcm", "45"),
        ("itc_on_hold", "164.72"),
        ("bank", "-500"),
    ] {
        assert_eq!(
            ledger.get_account_balance(account, None).await.unwrap(),
            decimal(expected),
            "{account}"
        );
    }
    assert!(
        ledger
            .get_trial_balance(reversed_on)
            .await
            .unwrap()
            .is_balanced
    );
    assert!(
        ledger
            .validate_integrity(reversed_on)
            .await
            .unwrap()
            .is_valid
    );
}
