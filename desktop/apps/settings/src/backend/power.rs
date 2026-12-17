//! Settings' Power page: the battery and its health, the power profile, and
//! "Restart into Windows". The timers (screen off, lock, sleep, lid action,
//! battery saver) are plain settings the page writes through `PrefsSet`; the
//! screen-off and lock timers are read and enforced by the shell's idle
//! engine, the lid action and battery saver by the shell's `lid` service.
//!
//! The system is reached through [`PowerPort`] (UPower, power-profiles-daemon
//! and logind; a fake in unit tests). The page names a profile from a closed
//! list of three and the host checks it against what power-profiles-daemon
//! lists now. "Restart into Windows" is refused unless the boot loader lists
//! the Windows entry.

use async_trait::async_trait;
use pikko_app_bridge::{Battery, BatteryState, PowerReply, Profile};
use serde_json::{Value, json};

/// The boot loader entry "Restart into Windows" asks for.
pub const WINDOWS_ENTRY: &str = "auto-windows";

const NO_PROFILE: &str = "That power mode isn't available on this computer.";
const NO_WINDOWS: &str = "I can't restart into Windows from here.";

/// UPower's `State` values.
const UPOWER_CHARGING: u32 = 1;
const UPOWER_DISCHARGING: u32 = 2;
const UPOWER_EMPTY: u32 = 3;
const UPOWER_FULL: u32 = 4;
const UPOWER_PENDING_CHARGE: u32 = 5;
const UPOWER_PENDING_DISCHARGE: u32 = 6;

/// What UPower says about the battery.
#[derive(Debug, Clone, PartialEq)]
pub struct RawBattery {
    pub percentage: f64,
    pub state: u32,
    /// Watt-hours it holds when full now, and when it was new.
    pub energy_full: f64,
    pub energy_full_design: f64,
}

/// The profile in use and the profiles listed, by power-profiles-daemon's
/// own names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProfiles {
    pub active: String,
    pub listed: Vec<String>,
}

/// The system, as the Power page uses it. Errors are plain words.
#[async_trait(?Send)]
pub trait PowerPort {
    /// The battery; `None` on a computer without one.
    async fn battery(&self) -> Result<Option<RawBattery>, String>;
    /// The profiles; `None` without power-profiles-daemon.
    async fn profiles(&self) -> Result<Option<RawProfiles>, String>;
    /// logind's `BootLoaderEntries`.
    async fn boot_entries(&self) -> Result<Vec<String>, String>;
    /// `ActiveProfile` of power-profiles-daemon.
    async fn set_profile(&self, name: &str) -> Result<(), String>;
    /// logind `SetRebootToBootLoaderEntry(entry)`, then `Reboot(true)`.
    async fn reboot_into_entry(&self, entry: &str) -> Result<(), String>;
}

/// Full charge over design charge, as a whole percent from 0 to 100; none
/// when either number is missing or zero (UPower reports 0 for what it
/// doesn't know).
#[allow(clippy::neg_cmp_op_on_partial_ord)] // NaN must be refused too
pub fn battery_health(energy_full: f64, energy_full_design: f64) -> Option<u8> {
    if !(energy_full > 0.0) || !(energy_full_design > 0.0) {
        return None;
    }
    Some(
        (energy_full / energy_full_design * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8,
    )
}

fn state_of(state: u32) -> BatteryState {
    match state {
        UPOWER_CHARGING | UPOWER_PENDING_CHARGE => BatteryState::Charging,
        UPOWER_EMPTY => BatteryState::Empty,
        UPOWER_FULL => BatteryState::Full,
        UPOWER_DISCHARGING | UPOWER_PENDING_DISCHARGE => BatteryState::Discharging,
        // Unknown: the safer thing to say is that it is not charging.
        _ => BatteryState::Discharging,
    }
}

/// The battery as the page shows it.
pub fn battery_view(raw: &RawBattery) -> Option<Battery> {
    if raw.percentage.is_nan() {
        return None;
    }
    Some(Battery {
        percent: raw.percentage.round().clamp(0.0, 100.0) as u8,
        state: state_of(raw.state),
        health_percent: battery_health(raw.energy_full, raw.energy_full_design),
    })
}

/// The profiles of `raw` the page knows how to name, in daemon order and
/// without repeats.
pub fn known_profiles(raw: &RawProfiles) -> Vec<Profile> {
    let mut out: Vec<Profile> = Vec::new();
    for p in raw.listed.iter().filter_map(|n| Profile::from_wire(n)) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Whether the boot loader lists the Windows entry.
pub fn has_windows_entry(entries: &[String]) -> bool {
    entries.iter().any(|e| e == WINDOWS_ENTRY)
}

pub struct Power {
    port: std::rc::Rc<dyn PowerPort>,
}

impl Power {
    pub fn new(port: std::rc::Rc<dyn PowerPort>) -> Power {
        Power { port }
    }

    /// The battery, the profiles and whether Windows can be restarted into.
    /// Each part that can't be read is left out: a missing daemon or boot
    /// loader hides its rows, it doesn't fail the page.
    pub async fn info(&self) -> Result<Value, String> {
        let battery = self
            .port
            .battery()
            .await
            .ok()
            .flatten()
            .and_then(|b| battery_view(&b));
        let (profile, profiles) = match self.port.profiles().await {
            Ok(Some(raw)) => (Profile::from_wire(&raw.active), known_profiles(&raw)),
            _ => (None, Vec::new()),
        };
        let windows_entry = self
            .port
            .boot_entries()
            .await
            .map(|e| has_windows_entry(&e))
            .unwrap_or(false);
        let reply = PowerReply {
            battery,
            profile,
            profiles,
            windows_entry,
        };
        serde_json::to_value(reply).map_err(|e| e.to_string())
    }

    /// Switches to `profile`, only when power-profiles-daemon lists it now.
    pub async fn set_profile(&self, profile: Profile) -> Result<Value, String> {
        let raw = self
            .port
            .profiles()
            .await?
            .ok_or_else(|| NO_PROFILE.to_owned())?;
        if !known_profiles(&raw).contains(&profile) {
            return Err(NO_PROFILE.to_owned());
        }
        self.port.set_profile(profile.wire()).await?;
        self.info().await
    }

    /// Asks the boot loader for Windows on the next start, then restarts.
    /// The page asks the person first; this refuses when the entry isn't
    /// listed, and never sets the entry without also restarting.
    pub async fn restart_into_windows(&self) -> Result<Value, String> {
        let entries = self.port.boot_entries().await?;
        if !has_windows_entry(&entries) {
            return Err(NO_WINDOWS.to_owned());
        }
        self.port.reboot_into_entry(WINDOWS_ENTRY).await?;
        Ok(json!(true))
    }
}
