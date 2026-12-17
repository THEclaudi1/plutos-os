//! The host's one way to tell a page something: every event a backend sends
//! goes through [`emit`] (`WindowHandle::emit` and `emit_tagged` call it),
//! and nothing else writes to a page.
//!
//! Test builds (`test-hooks`) also keep a ring of the last 500 events,
//! `{seq, event, tag}`, and a count per event (`"<event>"` and
//! `"<event>:<tag>"`), for the rig's one-event checks. The log holds names
//! only: the payload is never kept, so no secret can reach it, and `tag` is a
//! short non-secret label the emitter chooses (a setting's key name, a node
//! id, or empty). Release builds keep nothing.

use pikko_web_host::view;
use webkit6::WebView;

/// The ring's size.
#[cfg(feature = "test-hooks")]
pub const RING: usize = 500;

/// One recorded event: its place in the order, its name and its tag.
#[cfg(feature = "test-hooks")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logged {
    pub seq: u64,
    pub event: String,
    pub tag: String,
}

/// What the host has emitted to its pages. Empty and inert unless built with
/// `test-hooks`.
#[derive(Default)]
pub struct EventLog {
    #[cfg(feature = "test-hooks")]
    inner: std::cell::RefCell<Inner>,
}

#[cfg(feature = "test-hooks")]
#[derive(Default)]
struct Inner {
    seq: u64,
    ring: std::collections::VecDeque<Logged>,
    counts: std::collections::BTreeMap<String, u64>,
}

impl EventLog {
    /// Notes that `json` (an event, `{"event": "...", ...}`) was sent with
    /// `tag`. Only the event's name is read from it.
    #[cfg(feature = "test-hooks")]
    pub fn record(&self, json: &str, tag: &str) {
        let event = serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .and_then(|v| v.get("event").and_then(|e| e.as_str()).map(str::to_owned))
            .unwrap_or_else(|| "unknown".to_owned());
        let mut inner = self.inner.borrow_mut();
        inner.seq += 1;
        let seq = inner.seq;
        *inner.counts.entry(event.clone()).or_default() += 1;
        if !tag.is_empty() {
            *inner.counts.entry(format!("{event}:{tag}")).or_default() += 1;
        }
        if inner.ring.len() == RING {
            inner.ring.pop_front();
        }
        inner.ring.push_back(Logged {
            seq,
            event,
            tag: tag.to_owned(),
        });
    }

    #[cfg(not(feature = "test-hooks"))]
    #[inline]
    pub fn record(&self, _json: &str, _tag: &str) {}

    /// Everything emitted after `since` (0 for all still in the ring).
    #[cfg(feature = "test-hooks")]
    pub fn since(&self, since: u64) -> Vec<Logged> {
        self.inner
            .borrow()
            .ring
            .iter()
            .filter(|e| e.seq > since)
            .cloned()
            .collect()
    }

    /// How many of each event, `"<event>"` and `"<event>:<tag>"`.
    #[cfg(feature = "test-hooks")]
    pub fn counts(&self) -> std::collections::BTreeMap<String, u64> {
        self.inner.borrow().counts.clone()
    }
}

/// Sends `json` to the page in `view` (nothing when the page is not loaded)
/// and records it in `log`.
pub fn emit(log: &EventLog, view: Option<&WebView>, json: &str, tag: &str) {
    log.record(json, tag);
    if let Some(v) = view {
        view::emit_json(v, json);
    }
}
