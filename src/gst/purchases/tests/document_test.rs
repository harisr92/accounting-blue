//! Tests for what GST bills and debit notes share

use super::{bill_from, date, karnataka, line, local};
use crate::document::pricing::Document;
use crate::gst::invoice::StateCode;
use crate::gst::purchases::document::*;
use crate::gst::purchases::{BlockedCredit, ItcAmount, ItcEligibility, ItcStatus};
use crate::gst::tax::{GstRegime, IGST_CODE};
use crate::purchases::matching::{match_bill, MatchTolerance};
use bigdecimal::BigDecimal;

#[test]
fn test_only_eligible_lines_are_claimable() {
    let blocked = ItcEligibility::Blocked(BlockedCredit::FoodHealthAndHire);
    let bill = bill_from(
        local(),
        vec![line(1000, 18), line(200, 5).with_itc(blocked)],
    );
    let split = |cgst: i32| ItcAmount {
        igst: 0.into(),
        cgst: cgst.into(),
        sgst: cgst.into(),
    };
    assert_eq!(bill.claimable_itc().unwrap(), split(90));
    assert_eq!(
        bill.itc_with_status(ItcStatus::Ineligible).unwrap(),
        split(5)
    );
}

#[test]
fn test_another_states_cgst_and_sgst_cannot_be_claimed() {
    let karnataka_code = StateCode::parse("29").unwrap();
    // A hotel stay in Karnataka, billed by a Karnataka hotel to a Maharashtra company
    let hotel =
        bill_from(karnataka(), vec![line(1000, 18)]).with_place_of_supply(karnataka_code.clone());
    assert!(!hotel.is_inter_state());
    assert!(hotel.claimable_itc().unwrap().is_zero());
    assert_eq!(
        hotel.itc_status(&hotel.lines[0]),
        ItcStatus::PlaceOfSupplyRestricted
    );

    // The same place billed from Maharashtra bears IGST, which can be claimed
    let igst = bill_from(local(), vec![line(1000, 18)]).with_place_of_supply(karnataka_code);
    assert_eq!(igst.claimable_itc().unwrap().igst, BigDecimal::from(180));
}

#[test]
fn test_gst_bills_match_gst_orders() {
    let order = GstPurchaseOrder::new(
        "PO-1",
        date(2025, 11, 1),
        "Supplier",
        vec![line(1000, 18).item],
        GstRegime { inter_state: true },
    )
    .unwrap();
    assert_eq!(
        order.tax_breakdown().unwrap().tax(IGST_CODE),
        BigDecimal::from(180)
    );
    let matched = |value| {
        let bill =
            bill_from(karnataka(), vec![line(value, 18).for_order_line(0)]).for_order("PO-1");
        match_bill(&order, None, &[], &bill, &MatchTolerance::default()).unwrap()
    };
    assert!(matched(1000).issues().is_empty());
    assert!(!matched(1100).is_compliant());
}

#[test]
fn test_line_json_defaults_to_eligible_credit() {
    let json = serde_json::json!({ "item": line(1000, 18).item });
    let read: GstBillLine = serde_json::from_value(json).unwrap();
    assert_eq!(read, line(1000, 18));
}
