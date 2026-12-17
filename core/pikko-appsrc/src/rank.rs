//! "Best-maintained default with alternatives" across the three sources.

use crate::model::{AppEntry, Source};

#[derive(Debug, Clone, PartialEq)]
pub struct AppRow {
    pub default: AppEntry,
    pub others: Vec<AppEntry>,
}

const DAY: i64 = 86_400;

fn squash(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn same_app(a: &AppEntry, b: &AppEntry) -> bool {
    if a.app.source == b.app.source {
        return false; // never merge within one source
    }
    match (&a.appstream_id, &b.appstream_id) {
        (Some(x), Some(y)) if x == y => return true,
        (Some(_), Some(_)) => return false, // known to be different apps
        _ => {}
    }
    let (x, y) = (squash(&a.name), squash(&b.name));
    !x.is_empty() && x == y
}

fn source_order(s: Source) -> u8 {
    match s {
        Source::Apt => 0,
        Source::Flatpak => 1,
        Source::Snap => 2,
    }
}

fn score(e: &AppEntry, now: i64) -> u8 {
    let mut s = 0;
    if e.verified {
        s += 3;
    }
    if e.app.source == Source::Apt {
        s += 3;
    }
    if let Some(u) = e.updated_unix {
        let age = now - u;
        if age <= 365 * DAY {
            s += 2;
        }
        if age <= 90 * DAY {
            s += 1;
        }
    }
    s
}

/// Rows keep the order of their first entry, so they come out ordered like `search`.
pub fn merge(entries: Vec<AppEntry>, now_unix: i64) -> Vec<AppRow> {
    let mut groups: Vec<Vec<AppEntry>> = Vec::new();
    for e in entries {
        let home = groups.iter().position(|g| {
            g.iter().all(|m| m.app.source != e.app.source) && g.iter().any(|m| same_app(m, &e))
        });
        match home {
            Some(i) => groups[i].push(e),
            None => groups.push(vec![e]),
        }
    }
    groups
        .into_iter()
        .map(|mut g| {
            g.sort_by_key(|e| {
                (
                    std::cmp::Reverse(score(e, now_unix)),
                    source_order(e.app.source),
                )
            });
            let default = g.remove(0);
            AppRow { default, others: g }
        })
        .collect()
}
