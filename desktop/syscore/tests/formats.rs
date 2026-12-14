use chrono::NaiveDate;
use pikko_syscore::formats::*;

fn now() -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 11, 30)
        .unwrap()
        .and_hms_opt(14, 5, 0)
        .unwrap()
}

#[test]
fn indian_grouping() {
    assert_eq!(group_number(1234567, Grouping::Indian), "12,34,567");
    assert_eq!(group_number(1234567, Grouping::Western), "1,234,567");
    assert_eq!(group_number(999, Grouping::Indian), "999");
    assert_eq!(group_number(1000, Grouping::Indian), "1,000");
    assert_eq!(group_number(-123456, Grouping::Indian), "-1,23,456");
}

#[test]
fn samples_en_in_exact() {
    let s = samples("en_IN", now());
    assert_eq!(s.number, "12,34,567.50");
    assert_eq!(s.money, "₹12,34,567.50");
    assert_eq!(s.date, "30/11/2026");
    assert_eq!(s.time, "14:05");
    let s = samples("en_US", now());
    assert_eq!(s.number, "1,234,567.50");
    assert_eq!(s.money, "$1,234,567.50");
    assert_eq!(s.date, "11/30/2026");
    assert_eq!(s.time, "2:05 PM");
}

#[test]
fn unknown_region_falls_back() {
    assert_eq!(samples("xx_YY", now()), samples("en_US", now()));
    assert_eq!(samples("", now()), samples("en_US", now()));
    assert_eq!(samples("ta_IN.UTF-8", now()), samples("en_IN", now()));
}
