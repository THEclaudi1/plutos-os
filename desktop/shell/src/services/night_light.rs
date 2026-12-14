//! Night light's schedule. A one-minute timer in the shell works out
//! whether the screens should be warm now from the schedule in
//! `org.pikkoos.displays` (`night-light-schedule`: `manual`, `sunset` or
//! `custom`, with `night-light-from` and `night-light-to`), the zone in
//! `/etc/timezone` and that zone's position in tzdata's `zone1970.tab`
//! (sunrise and sunset need no network and no location service), using
//! `pikko_syscore::schedule::night_light_on`. The result goes to the gamma
//! ramp of the control centre's Night light (`Host::set_night_light_scheduled`).
//!
//! It stores nothing: in `manual` mode `org.pikkoos.shell night-light` (the
//! switch in the control centre) is the whole state and the timer leaves it
//! alone; in the other modes the timer only acts when the schedule turns
//! over (the first look, a changed setting, dusk, dawn), so a person who
//! switches Night light off at night is not overruled again a minute later.

use std::cell::Cell;
use std::io::Read;
use std::time::Duration;

use chrono::{Local, NaiveTime, Utc};
use gtk4::gio::{self, prelude::*};
use pikko_syscore::schedule::{NightMode, night_light_on};
use pikko_syscore::sun::zone_clock;

pub const SCHEMA: &str = "org.pikkoos.displays";
const KEYS: [&str; 3] = ["night-light-schedule", "night-light-from", "night-light-to"];
const TIMEZONE_FILE: &str = "/etc/timezone";
const ZONE_TABLE: &str = "/usr/share/zoneinfo/zone1970.tab";
/// The most read from either file.
const MAX_FILE: u64 = 256 * 1024;
/// The times used when the settings hold something that isn't `HH:MM`
/// (the schema's defaults).
const DEFAULT_FROM: (u32, u32) = (21, 0);
const DEFAULT_TO: (u32, u32) = (7, 0);

/// How often the schedule is looked at: a minute (under test hooks,
/// `PIKKO_NIGHT_TICK_S` seconds, so a rig doesn't wait).
pub fn tick_period() -> Duration {
    #[cfg(feature = "test-hooks")]
    if let Some(s) = std::env::var("PIKKO_NIGHT_TICK_S")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| (1..=60).contains(s))
    {
        return Duration::from_secs(s);
    }
    Duration::from_secs(60)
}

pub struct Driver {
    settings: gio::Settings,
    /// What the schedule last said while it was in charge.
    last: Cell<Option<bool>>,
}

impl Driver {
    /// `None` when the installed schema doesn't have the schedule's keys
    /// (an older one would abort the process on an unknown key).
    pub fn new() -> Option<Driver> {
        let source = gio::SettingsSchemaSource::default()?;
        let schema = source.lookup(SCHEMA, true)?;
        KEYS.iter().all(|k| schema.has_key(k)).then(|| Driver {
            settings: gio::Settings::new(SCHEMA),
            last: Cell::new(None),
        })
    }

    pub fn settings(&self) -> &gio::Settings {
        &self.settings
    }

    /// A schedule setting changed: the next look acts on what it says.
    pub fn reset(&self) {
        self.last.set(None);
    }

    fn mode(&self) -> NightMode {
        match self.settings.string("night-light-schedule").as_str() {
            "sunset" => NightMode::Sunset,
            "custom" => NightMode::Custom,
            _ => NightMode::Manual,
        }
    }

    fn time(&self, key: &str, default: (u32, u32)) -> NaiveTime {
        NaiveTime::parse_from_str(self.settings.string(key).as_str(), "%H:%M")
            .ok()
            .or_else(|| NaiveTime::from_hms_opt(default.0, default.1, 0))
            .unwrap_or(NaiveTime::MIN)
    }

    /// One look at the schedule: `Some(on)` when Night light is to be set
    /// so now, `None` when nothing is to change (manual mode, or it
    /// already is what the schedule says).
    pub fn tick(&self) -> Option<bool> {
        let mode = self.mode();
        if mode == NightMode::Manual {
            self.last.set(None);
            return None;
        }
        let (now, sun) = clock();
        let want = night_light_on(
            mode,
            self.time("night-light-from", DEFAULT_FROM),
            self.time("night-light-to", DEFAULT_TO),
            sun,
            now,
            false,
        );
        if self.last.replace(Some(want)) == Some(want) {
            None
        } else {
            Some(want)
        }
    }
}

/// The time of day now in the computer's zone, and today's sunrise and
/// sunset there (none when the zone or its position is unknown, or the sun
/// doesn't rise or set today).
fn clock() -> (NaiveTime, Option<(NaiveTime, NaiveTime)>) {
    let zone = read_small(TIMEZONE_FILE).unwrap_or_default();
    let table = read_small(ZONE_TABLE).unwrap_or_default();
    zone_clock(&zone, &table, Utc::now()).unwrap_or_else(|| (Local::now().time(), None))
}

fn read_small(path: &str) -> Option<String> {
    let mut s = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE)
        .read_to_string(&mut s)
        .ok()?;
    Some(s)
}
