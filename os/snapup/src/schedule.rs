//! When snapshot updates may run. Pure decisions; the facts are gathered by the binary.
use crate::modes::Mode;
use chrono::NaiveTime;
use pikko_os_core::{PowerFacts, on_power};

pub const WORDS_PLUG_IN: &str = "Plug in the charger and don't turn the computer off.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub start_hour: u32,
    pub end_hour: u32,
    /// The person allowed big downloads on a metered connection.
    pub allow_metered: bool,
}

impl Window {
    /// Start inclusive, end exclusive; a window like 23 to 3 wraps past midnight.
    pub fn contains(&self, t: NaiveTime) -> bool {
        use chrono::Timelike;
        let h = t.hour();
        match self.start_hour.cmp(&self.end_hour) {
            std::cmp::Ordering::Less => h >= self.start_hour && h < self.end_hour,
            std::cmp::Ordering::Greater => h >= self.start_hour || h < self.end_hour,
            std::cmp::Ordering::Equal => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunFacts {
    /// Task 7's `power::on_power`: no battery counts as power.
    pub on_power: bool,
    pub metered: bool,
    pub idle: bool,
    pub apt_busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Manual,
    OutsideWindow,
    OnBattery,
    Metered,
    NotIdle,
    AptBusy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Run,
    Skip(Why),
}

/// Automatic and Tell-me-first both prepare in the window (nothing changes until a restart, and
/// restarting is never forced); Manual never runs on its own.
pub fn due(now_local: NaiveTime, mode: Mode, win: Window, facts: &RunFacts) -> Decision {
    if mode == Mode::Manual {
        return Decision::Skip(Why::Manual);
    }
    if !win.contains(now_local) {
        return Decision::Skip(Why::OutsideWindow);
    }
    if !facts.on_power {
        return Decision::Skip(Why::OnBattery);
    }
    if facts.metered && !win.allow_metered {
        return Decision::Skip(Why::Metered);
    }
    if facts.apt_busy {
        return Decision::Skip(Why::AptBusy);
    }
    if !facts.idle {
        return Decision::Skip(Why::NotIdle);
    }
    Decision::Run
}

/// The "tonight" restart: only when the computer is idle and on power. Otherwise it waits for the
/// next night. Never forced.
pub fn restart_tonight_ok(idle_hint: bool, on_power: bool) -> bool {
    idle_hint && on_power
}

/// Firmware updates must not start on battery.
pub fn firmware_ok(p: &PowerFacts) -> Result<(), &'static str> {
    if on_power(p) {
        Ok(())
    } else {
        Err(WORDS_PLUG_IN)
    }
}

/// NetworkManager `Metered`: 1 yes, 3 guess-yes.
pub fn metered_from_nm(value: u32) -> bool {
    matches!(value, 1 | 3)
}
