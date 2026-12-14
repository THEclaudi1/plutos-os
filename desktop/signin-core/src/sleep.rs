use std::time::{Duration, Instant};

/// Under logind's 5 s default inhibitor delay.
pub const SLEEP_LOCK_WAIT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepInput {
    PrepareForSleep(bool),
    Covered(bool),
    Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepCmd {
    RequestLock,
    ReleaseInhibitor,
    TakeInhibitor,
}

#[derive(Debug, Clone, Default)]
pub struct SleepGate {
    covered: bool,
    waiting_since: Option<Instant>,
}

impl SleepGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn step(&mut self, i: SleepInput, now: Instant) -> Vec<SleepCmd> {
        match i {
            SleepInput::PrepareForSleep(true) => {
                if self.covered {
                    vec![SleepCmd::ReleaseInhibitor]
                } else {
                    self.waiting_since = Some(now);
                    vec![SleepCmd::RequestLock]
                }
            }
            SleepInput::PrepareForSleep(false) => {
                self.waiting_since = None;
                vec![SleepCmd::TakeInhibitor]
            }
            SleepInput::Covered(c) => {
                self.covered = c;
                if c && self.waiting_since.take().is_some() {
                    vec![SleepCmd::ReleaseInhibitor]
                } else {
                    vec![]
                }
            }
            SleepInput::Tick => match self.waiting_since {
                Some(t) if now.duration_since(t) >= SLEEP_LOCK_WAIT => {
                    self.waiting_since = None;
                    vec![SleepCmd::ReleaseInhibitor]
                }
                _ => vec![],
            },
        }
    }
}
