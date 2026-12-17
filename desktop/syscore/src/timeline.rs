//! The overview's timeline: what the assistant did today, oldest to newest,
//! ending with a fixed "Now" item.
use chrono::{DateTime, Local, TimeZone};
use pikko_ipc::HistoryItem;
use uuid::Uuid;

use crate::text::clean_label;

const SUMMARY_MAX: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineItem {
    /// "11:03"; a date for another day; "Now" for the last item.
    pub label: String,
    pub summary: String,
    pub change_id: Option<Uuid>,
    pub undoable: bool,
}

/// An item with no change id cannot be undone from here, whatever the agent
/// said, so `undoable` needs both.
pub fn items(history: &[HistoryItem], now: DateTime<Local>) -> Vec<TimelineItem> {
    let today = now.date_naive();
    let mut dated: Vec<(DateTime<Local>, &HistoryItem)> = history
        .iter()
        .filter_map(|h| {
            let at = i64::try_from(h.at_unix).ok()?;
            let t = Local.timestamp_opt(at, 0).single()?;
            (t.date_naive() == today).then_some((t, h))
        })
        .collect();
    dated.sort_by_key(|(t, _)| *t);
    let mut out: Vec<TimelineItem> = dated
        .into_iter()
        .map(|(t, h)| TimelineItem {
            label: label_for(t, today),
            summary: clean_label(&h.summary, SUMMARY_MAX),
            change_id: h.change_id,
            undoable: h.undoable && h.change_id.is_some(),
        })
        .collect();
    out.push(TimelineItem {
        label: "Now".into(),
        summary: "This is where things stand now".into(),
        change_id: None,
        undoable: false,
    });
    out
}

/// "11:03" for today, "2026-12-01" for any other day.
fn label_for(t: DateTime<Local>, today: chrono::NaiveDate) -> String {
    if t.date_naive() == today {
        t.format("%H:%M").to_string()
    } else {
        t.format("%Y-%m-%d").to_string()
    }
}
