//! The flag the pause latch trips to stop a running `post_until_stopped`
//! loop or a long `Type` within a few milliseconds. Pure: every platform
//! compiles it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Cloning shares the flag: whoever holds a clone sees the same state.
#[derive(Debug, Clone, Default)]
pub struct BreakFlag(Arc<AtomicBool>);

impl BreakFlag {
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks whatever is running to stop.
    pub fn trip(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_tripped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Cleared when the next action starts.
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn break_flag_trips_and_resets() {
        let flag = BreakFlag::new();
        assert!(!flag.is_tripped());
        flag.trip();
        assert!(flag.is_tripped());
        flag.trip();
        assert!(flag.is_tripped(), "tripping twice is still tripped");
        flag.reset();
        assert!(!flag.is_tripped());
    }

    #[test]
    fn a_clone_sees_the_same_flag_from_another_thread() {
        let flag = BreakFlag::new();
        let theirs = flag.clone();
        std::thread::spawn(move || theirs.trip()).join().unwrap();
        assert!(flag.is_tripped());
    }
}
