//! Regional format samples. Pure: the caller supplies the clock.
use chrono::{NaiveDateTime, Timelike};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    Western,
    Indian,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatSamples {
    pub number: String,
    pub money: String,
    pub date: String,
    pub time: String,
}

pub fn group_number(n: i64, g: Grouping) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut groups: Vec<&str> = Vec::new();
    let mut end = digits.len();
    let mut size = 3;
    while end > 0 {
        let start = end.saturating_sub(size);
        groups.push(&digits[start..end]);
        end = start;
        if g == Grouping::Indian {
            size = 2;
        }
    }
    groups.reverse();
    let sign = if n < 0 { "-" } else { "" };
    format!("{sign}{}", groups.join(","))
}

pub fn samples(region: &str, now: NaiveDateTime) -> FormatSamples {
    let base = region.split('.').next().unwrap_or("");
    let country = base.split('_').nth(1).unwrap_or("");
    let (grouping, symbol) = match country {
        "IN" => (Grouping::Indian, "₹"),
        "GB" => (Grouping::Western, "£"),
        _ => (Grouping::Western, "$"),
    };
    let number = format!("{}.50", group_number(1_234_567, grouping));
    let money = format!("{symbol}{number}");
    let (date, time) = match country {
        "IN" => (
            now.format("%d/%m/%Y").to_string(),
            now.format("%H:%M").to_string(),
        ),
        "GB" => (
            now.format("%d/%m/%Y").to_string(),
            now.format("%H:%M").to_string(),
        ),
        _ => {
            let h = now.hour() % 12;
            let h = if h == 0 { 12 } else { h };
            let ampm = if now.hour() < 12 { "AM" } else { "PM" };
            (
                now.format("%m/%d/%Y").to_string(),
                format!("{h}:{:02} {ampm}", now.minute()),
            )
        }
    };
    FormatSamples {
        number,
        money,
        date,
        time,
    }
}

/// [`samples`] for the local time now.
pub fn samples_now(region: &str) -> FormatSamples {
    samples(region, chrono::Local::now().naive_local())
}
