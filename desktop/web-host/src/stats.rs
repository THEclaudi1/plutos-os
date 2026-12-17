//! What the host refused, for the test hooks (`ShellTestState`). Kept per
//! thread: GTK and WebKit run on the main thread only.

use std::cell::RefCell;

/// How many refused URIs are kept (the oldest go first).
pub const MAX_REFUSED: usize = 64;
/// Refused URIs are cut to this many characters.
pub const MAX_URI_CHARS: usize = 256;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Navigations and new windows refused, oldest first.
    pub refused_loads: Vec<String>,
    /// Bridge messages refused (too big, malformed, not allowed).
    pub bridge_errors: u32,
}

thread_local! {
    static STATS: RefCell<Stats> = RefCell::new(Stats::default());
}

pub fn record_refused(uri: &str) {
    let uri: String = uri.chars().take(MAX_URI_CHARS).collect();
    STATS.with_borrow_mut(|s| {
        if s.refused_loads.len() == MAX_REFUSED {
            s.refused_loads.remove(0);
        }
        s.refused_loads.push(uri);
    });
}

pub fn record_bridge_error() {
    STATS.with_borrow_mut(|s| s.bridge_errors = s.bridge_errors.saturating_add(1));
}

pub fn snapshot() -> Stats {
    STATS.with_borrow(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_loads_are_bounded() {
        for i in 0..MAX_REFUSED + 5 {
            record_refused(&format!("http://x/{i}"));
        }
        record_refused(&"y".repeat(10_000));
        let s = snapshot();
        assert_eq!(s.refused_loads.len(), MAX_REFUSED);
        assert_eq!(s.refused_loads[0], "http://x/6");
        assert_eq!(s.refused_loads.last().unwrap().len(), MAX_URI_CHARS);
    }

    #[test]
    fn bridge_errors_count() {
        let before = snapshot().bridge_errors;
        record_bridge_error();
        record_bridge_error();
        assert_eq!(snapshot().bridge_errors, before + 2);
    }
}
