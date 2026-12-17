//! Pure schedule rules: night light, colour scheme and sleep timers.
use chrono::NaiveTime;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NightMode {
    Manual,
    Sunset,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchemeMode {
    Follow,
    Light,
    Dark,
    Auto,
}

impl SchemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SchemeMode::Follow => "follow",
            SchemeMode::Light => "light",
            SchemeMode::Dark => "dark",
            SchemeMode::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
}

/// `from <= now < to`, wrapping midnight when `from > to`. `from == to` is empty.
fn in_window(from: NaiveTime, to: NaiveTime, now: NaiveTime) -> bool {
    if from <= to {
        from <= now && now < to
    } else {
        now >= from || now < to
    }
}

pub fn night_light_on(
    mode: NightMode,
    from: NaiveTime,
    to: NaiveTime,
    sun: Option<(NaiveTime, NaiveTime)>,
    now: NaiveTime,
    manual_on: bool,
) -> bool {
    match mode {
        NightMode::Manual => manual_on,
        NightMode::Sunset => sun.is_some_and(|(rise, set)| in_window(set, rise, now)),
        NightMode::Custom => in_window(from, to, now),
    }
}

/// 0 minutes means never.
pub fn sleep_after(on_battery: bool, ac_minutes: u32, battery_minutes: u32) -> Option<Duration> {
    let m = if on_battery {
        battery_minutes
    } else {
        ac_minutes
    };
    (m > 0).then(|| Duration::from_secs(u64::from(m) * 60))
}

pub fn scheme_for(
    mode: SchemeMode,
    sun: Option<(NaiveTime, NaiveTime)>,
    now: NaiveTime,
) -> Option<ColorScheme> {
    match mode {
        SchemeMode::Follow => None,
        SchemeMode::Light => Some(ColorScheme::Light),
        SchemeMode::Dark => Some(ColorScheme::Dark),
        SchemeMode::Auto => {
            let (rise, set) = sun.unwrap_or((
                NaiveTime::from_hms_opt(7, 0, 0).unwrap(),
                NaiveTime::from_hms_opt(19, 0, 0).unwrap(),
            ));
            Some(if in_window(set, rise, now) {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            })
        }
    }
}
