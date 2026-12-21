//! GST purchases: a bill with blocked credit, a reverse charge with its self-invoice, and the
//! credit to reverse on a bill left unpaid

use accounting_core::gst::purchases::{
    gst_purchase_accounts, unpaid_reversal, with_gst_reverse_charge, BlockedCredit,
    GstPurchaseDocument,
};
use accounting_core::{
    validate_gst_bill, Entry, GstBill, GstBillLine, GstLineItem, Gstin, HsnMaster, ItcEligibility,
    SelfInvoice, SellerRegistration, StateCode,
};
use bigdecimal::BigDecimal;
use chrono::NaiveDate;

fn print_entries(entries: &[Entry]) {
    for entry in entries {
        println!(
            "   {:?} {:<16} {:>9}",
            entry.entry_type, entry.account_id, entry.amount
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("📦 Accounting Core - GST Purchases Example\n");

    let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).ok_or("bad date");
    let us = Gstin::parse("27AAPFU0939F2ZU")?;
    let item = |code: &str, name: &str, value: i32, rate: i32| {
        GstLineItem::new(
            code,
            name,
            BigDecimal::from(1),
            BigDecimal::from(value),
            BigDecimal::from(rate),
        )
    };
    let accounts = with_gst_reverse_charge(
        gst_purchase_accounts(
            "payable",
            "supplies",
            "cgst-input",
            "sgst-input",
            "igst-input",
        ),
        "cgst-rcm",
        "sgst-rcm",
        "igst-rcm",
    );

    // The tax on staff catering can't be claimed, so it goes to the cost
    let billed_on = date(2025, 11, 15)?;
    let catering = GstBillLine::from(item("996331", "Catering", 200, 5)?)
        .with_account("staff-welfare")
        .with_itc(ItcEligibility::Blocked(BlockedCredit::FoodHealthAndHire));
    let bill = GstBill::new(
        "S/104",
        billed_on,
        "Everything Traders",
        Gstin::parse("27AAPFU0939F1ZV")?,
        us.clone(),
        vec![item("4802", "Paper", 1000, 18)?.into(), catering],
    )?;
    println!(
        "1. S/104: {} owed, {} of credit, claim by {}",
        bill.amount_payable()?,
        bill.claimable_itc()?.total(),
        bill.itc_deadline(None)
    );
    print_entries(&bill.to_entries(&accounts)?);

    // Under a reverse charge the buyer owes the tax; an unregistered supplier needs a self-invoice
    let freelancer = SellerRegistration::Unregistered {
        state: StateCode::parse("27")?,
    };
    let service = item("998314", "IT services", 500, 18)?;
    let rcm = GstBill::new(
        "7",
        billed_on,
        "A Freelancer",
        freelancer,
        us,
        vec![service.into()],
    )?
    .under_reverse_charge();
    println!("\n2. Reverse charge: {} owed", rcm.amount_payable()?);
    for issue in validate_gst_bill(&rcm, billed_on, HsnMaster::global()).issues() {
        println!("   ⚠️  {issue}");
    }
    let rcm = rcm.with_self_invoice(SelfInvoice::new("SI/1", date(2025, 11, 20)?, billed_on)?);
    let report = validate_gst_bill(&rcm, billed_on, HsnMaster::global());
    println!("   Issues with SI/1: {}", report.issues().len());
    print_entries(&rcm.to_entries(&accounts)?);

    // Half of S/104 is still unpaid after 180 days
    let half = BigDecimal::from(695);
    if let Some(reversal) = unpaid_reversal(&bill, &half, date(2026, 5, 31)?)? {
        println!("\n3. Credit to reverse (Rule 37): {}", reversal.total());
        print_entries(&reversal.reversal_entries(&accounts, "itc-on-hold")?);
    }
    Ok(())
}
