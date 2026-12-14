use chrono::{Duration, NaiveDateTime};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleptKind {
    Updates,
    Unfinished,
    Weather,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SleptCard {
    pub kind: SleptKind,
    pub text: String,
}

const STAMP: &str = "%Y-%m-%dT%H:%M:%S";

/// Counts distinct packages with an `upgrade` line after `since` (log times are local).
pub fn updates_card(
    dpkg_log: &str,
    since: NaiveDateTime,
    restart_needed: bool,
) -> Option<SleptCard> {
    let mut pkgs: HashSet<&str> = HashSet::new();
    for line in dpkg_log.lines() {
        let mut w = line.split_whitespace();
        let (Some(d), Some(t), Some(action), Some(pkg)) = (w.next(), w.next(), w.next(), w.next())
        else {
            continue;
        };
        if action != "upgrade" {
            continue;
        }
        let Ok(at) = NaiveDateTime::parse_from_str(&format!("{d} {t}"), "%Y-%m-%d %H:%M:%S") else {
            continue;
        };
        if at > since {
            pkgs.insert(pkg.split(':').next().unwrap_or(pkg));
        }
    }
    let n = pkgs.len();
    if n == 0 {
        return None;
    }
    let noun = if n == 1 { "update" } else { "updates" };
    let tail = if restart_needed {
        "Restart to finish."
    } else {
        "Nothing needs a restart."
    };
    Some(SleptCard {
        kind: SleptKind::Updates,
        text: format!("{n} {noun} installed. {tail}"),
    })
}

pub fn held_text(n: u32) -> Option<String> {
    match n {
        0 => None,
        1 => Some("1 notification is waiting.".to_string()),
        n => Some(format!("{n} notifications are waiting.")),
    }
}

/// Content of `lock-since` (R19).
pub fn since_file(session_id: &str, at: NaiveDateTime) -> String {
    format!("{session_id}\n{}\n", at.format(STAMP))
}

/// The file's time when the id matches and it is neither in the future nor over 30 days old; else `now`.
pub fn parse_since(file: &str, session_id: &str, now: NaiveDateTime) -> NaiveDateTime {
    let mut lines = file.lines();
    let (Some(id), Some(ts)) = (lines.next(), lines.next()) else {
        return now;
    };
    if id != session_id {
        return now;
    }
    match NaiveDateTime::parse_from_str(ts.trim(), STAMP) {
        Ok(t) if t <= now && now - t <= Duration::days(30) => t,
        _ => now,
    }
}
