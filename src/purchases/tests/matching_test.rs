//! Tests for matching bills to orders and receipts

use crate::document::discount::Discount;
use crate::document::line::LineItem;
use crate::document::tax::FlatRate;
use crate::purchases::bill::Bill;
use crate::purchases::line::PurchaseLine;
use crate::purchases::matching::*;
use crate::purchases::order::PurchaseOrder;
use crate::purchases::receipt::{GoodsReceipt, ReceiptLine};
use bigdecimal::BigDecimal;
use chrono::NaiveDate;
use std::str::FromStr;

type Order = PurchaseOrder<FlatRate>;

fn dec(value: &str) -> BigDecimal {
    BigDecimal::from_str(value).unwrap()
}

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2025, 3, day).unwrap()
}

fn chairs(quantity: &str, price: &str) -> LineItem {
    LineItem::new("Chair", dec(quantity), dec(price), dec("20")).unwrap()
}

fn order() -> Order {
    PurchaseOrder::new(
        "PO-1",
        date(5),
        "Chairs Ltd",
        vec![chairs("10", "50")],
        FlatRate::new("VAT"),
    )
    .unwrap()
}

fn receipt(received: &str, rejected: &str) -> GoodsReceipt {
    let line = ReceiptLine::new(0, dec(received))
        .and_then(|line| line.with_rejected(dec(rejected)))
        .unwrap();
    GoodsReceipt::new(&order(), "GR-1", date(8), vec![line]).unwrap()
}

fn bill(number: &str, quantity: &str, price: &str) -> Bill<FlatRate> {
    let line = PurchaseLine::from(chairs(quantity, price)).for_order_line(0);
    Bill::new(
        number,
        date(10),
        "Chairs Ltd",
        vec![line],
        FlatRate::new("VAT"),
    )
    .unwrap()
    .for_order("PO-1")
}

fn issues(
    receipts: Option<&[GoodsReceipt]>,
    earlier: &[Bill<FlatRate>],
    bill: &Bill<FlatRate>,
) -> Vec<MatchIssue> {
    match_bill(
        &order(),
        receipts,
        earlier,
        bill,
        &MatchTolerance::default(),
    )
    .unwrap()
    .into_issues()
}

#[test]
fn test_bill_for_what_was_accepted_at_the_orders_price_matches() {
    let receipts = [receipt("10", "0")];
    assert_eq!(issues(Some(&receipts), &[], &bill("S-1", "10", "50")), []);
}

#[test]
fn test_rejected_goods_may_not_be_billed() {
    let receipts = [receipt("10", "2")];
    assert_eq!(issues(Some(&receipts), &[], &bill("S-1", "8", "50")), []);
    assert_eq!(
        issues(Some(&receipts), &[], &bill("S-1", "10", "50")),
        [MatchIssue::BilledOverAccepted {
            order_line: 0,
            billed: dec("10"),
            accepted: dec("8"),
        }]
    );
}

#[test]
fn test_nothing_received_is_an_error_unless_the_match_is_two_way() {
    let bill = bill("S-1", "1", "50");
    assert!(matches!(
        issues(Some(&[]), &[], &bill)[..],
        [MatchIssue::BilledOverAccepted { .. }]
    ));
    assert_eq!(issues(None, &[], &bill), []);
}

#[test]
fn test_earlier_bills_count_towards_the_order() {
    let earlier = [bill("S-1", "6", "50")];
    assert_eq!(issues(None, &earlier, &bill("S-2", "4", "50")), []);
    assert_eq!(
        issues(None, &earlier, &bill("S-2", "5", "50")),
        [MatchIssue::BilledOverOrdered {
            order_line: 0,
            billed: dec("11"),
            ordered: dec("10"),
        }]
    );
    let other_order = [bill("S-1", "6", "50").for_order("PO-2")];
    assert_eq!(issues(None, &other_order, &bill("S-2", "10", "50")), []);
}

#[test]
fn test_a_bill_entered_twice_is_found_whatever_its_case() {
    let earlier = [bill("s-1", "1", "50")];
    assert_eq!(
        issues(None, &earlier, &bill("S-1", "1", "50")),
        [MatchIssue::DuplicateBill("S-1".to_string())]
    );
}

#[test]
fn test_a_higher_price_is_an_error_and_a_lower_one_a_warning() {
    let dearer = issues(None, &[], &bill("S-1", "4", "51"));
    assert_eq!(
        dearer,
        [MatchIssue::PriceAboveOrder {
            line: 0,
            billed: dec("204"),
            expected: dec("200"),
        }]
    );
    let report = match_bill(
        &order(),
        None,
        &[],
        &bill("S-1", "4", "49"),
        &MatchTolerance::default(),
    )
    .unwrap();
    assert!(report.is_compliant());
    assert!(matches!(
        report.issues(),
        [MatchIssue::PriceBelowOrder { .. }]
    ));
}

#[test]
fn test_tolerance_allows_small_differences() {
    let tolerance = MatchTolerance {
        price_percent: dec("2"),
        quantity_percent: dec("10"),
    };
    let matched = |bill| match_bill(&order(), None, &[], &bill, &tolerance).unwrap();
    assert!(matched(bill("S-1", "11", "51")).issues().is_empty());
    assert!(!matched(bill("S-1", "11", "52")).is_compliant());
    assert!(!matched(bill("S-1", "12", "50")).is_compliant());
}

#[test]
fn test_a_discount_the_bill_leaves_out_is_a_higher_price() {
    let order = order().with_discount(Discount::Percent(dec("10"))).unwrap();
    let matched =
        |bill: Bill<_>| match_bill(&order, None, &[], &bill, &MatchTolerance::default()).unwrap();
    assert!(!matched(bill("S-1", "10", "50")).is_compliant());
    let discounted = bill("S-1", "10", "50")
        .with_discount(Discount::Percent(dec("10")))
        .unwrap();
    assert!(matched(discounted).issues().is_empty());
}

#[test]
fn test_header_and_unordered_lines_are_checked() {
    let stray = Bill::new(
        "S-1",
        date(4),
        "Tables Ltd",
        vec![chairs("1", "50").into()],
        FlatRate::new("VAT"),
    )
    .unwrap();
    assert_eq!(
        issues(None, &[], &stray),
        [
            MatchIssue::OrderMismatch {
                billed: None,
                order: "PO-1".to_string()
            },
            MatchIssue::SupplierMismatch {
                billed: "Tables Ltd".to_string(),
                ordered: "Chairs Ltd".to_string()
            },
            MatchIssue::BillBeforeOrder {
                bill_date: date(4),
                order_date: date(5)
            },
            MatchIssue::NotOrdered { line: 0 },
        ]
    );
}

#[test]
fn test_an_order_line_edited_to_zero_does_not_panic() {
    let mut order = order();
    order.lines[0].quantity = dec("0");
    let report = match_bill(
        &order,
        None,
        &[],
        &bill("S-1", "1", "50"),
        &MatchTolerance::default(),
    )
    .unwrap();
    assert!(!report.is_compliant());
}

#[test]
fn test_progress_says_what_is_still_to_come() {
    let progress = order_progress(
        &order(),
        &[receipt("6", "1"), receipt("2", "0")],
        &[bill("S-1", "4", "50")],
    );
    assert_eq!(progress.len(), 1);
    assert_eq!(progress[0].accepted, dec("7"));
    assert_eq!(progress[0].to_receive(), dec("3"));
    assert_eq!(progress[0].to_bill(), dec("3"));
}
