//! Settings' Date & time page: whether the clock follows the network, and the
//! time zone. 12 or 24 hour is the `ClockFormat` setting, which the page
//! writes through `PrefsSet`.
//!
//! The system is `org.freedesktop.timedate1` on the system bus (`SetNTP`,
//! `SetTimezone`), called interactively so polkit asks through the session's
//! agent. A zone is accepted only if `zone1970.tab` lists it, so the page can
//! never name a path or a made-up zone.

use std::path::PathBuf;

use pikko_app_bridge::TimeInfoReply;
use serde_json::Value;
use zbus::{Connection, Proxy};

const FAILED: &str = "I couldn't change that.";
const NO_TIMEDATED: &str = "I can't reach the clock service.";
const NOT_A_ZONE: &str = "That isn't a time zone I can offer.";
const NO_ZONES: &str = "I can't list time zones on this computer.";

const ZONE_TAB: &str = "/usr/share/zoneinfo/zone1970.tab";
/// The most of the zone list that is read.
const MAX_TAB: u64 = 1024 * 1024;

const TIMEDATE: &str = "org.freedesktop.timedate1";
const TIMEDATE_PATH: &str = "/org/freedesktop/timedate1";

pub struct Time {
    zone_tab: PathBuf,
}

/// The zones `zone1970.tab` lists, sorted, without repeats. Its lines are
/// `countries<TAB>coordinates<TAB>zone[<TAB>comment]`; comments start with `#`.
/// A name that is not plain (letters, digits, `/`, `_`, `-`, `+`) is dropped.
pub fn parse_zone_tab(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split('\t').nth(2))
        .map(str::trim)
        .filter(|z| {
            !z.is_empty()
                && z.len() <= 64
                && !z.starts_with('/')
                && !z.split('/').any(|p| p.is_empty() || p == "." || p == "..")
                && z.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
        })
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Whether `zone` is one of `zones`.
pub fn zone_listed(zones: &[String], zone: &str) -> bool {
    zones.iter().any(|z| z == zone)
}

impl Time {
    pub fn production() -> Time {
        Time {
            zone_tab: PathBuf::from(ZONE_TAB),
        }
    }

    fn zones(&self) -> Result<Vec<String>, String> {
        use std::io::Read;
        let mut text = String::new();
        std::fs::File::open(&self.zone_tab)
            .and_then(|f| f.take(MAX_TAB).read_to_string(&mut text))
            .map_err(|_| NO_ZONES.to_owned())?;
        let zones = parse_zone_tab(&text);
        if zones.is_empty() {
            return Err(NO_ZONES.to_owned());
        }
        Ok(zones)
    }

    async fn proxy(conn: &Connection) -> Result<Proxy<'static>, String> {
        zbus::proxy::Builder::new(conn)
            .destination(TIMEDATE)
            .path(TIMEDATE_PATH)
            .interface(TIMEDATE)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|_| NO_TIMEDATED.to_owned())
    }

    /// `TimeInfo`.
    pub async fn info(&self) -> Result<Value, String> {
        let zones = self.zones()?;
        let conn = Connection::system()
            .await
            .map_err(|_| NO_TIMEDATED.to_owned())?;
        let p = Self::proxy(&conn).await?;
        let ntp: bool = p
            .get_property("NTP")
            .await
            .map_err(|_| NO_TIMEDATED.to_owned())?;
        let can_ntp: bool = p.get_property("CanNTP").await.unwrap_or(false);
        let zone: String = p
            .get_property("Timezone")
            .await
            .map_err(|_| NO_TIMEDATED.to_owned())?;
        let reply = TimeInfoReply {
            ntp,
            can_ntp,
            zone,
            zones,
        };
        serde_json::to_value(reply).map_err(|_| FAILED.to_owned())
    }

    /// `TimeSetAuto`: `SetNTP(on, interactive = true)`.
    pub async fn set_auto(&self, on: bool) -> Result<Value, String> {
        let conn = Connection::system()
            .await
            .map_err(|_| NO_TIMEDATED.to_owned())?;
        let p = Self::proxy(&conn).await?;
        let r: Result<(), zbus::Error> = p.call("SetNTP", &(on, true)).await;
        r.map_err(|e| {
            eprintln!("pikko-settings: SetNTP failed: {e}");
            FAILED.to_owned()
        })?;
        self.info().await
    }

    /// `TimeSetZone`: only a zone the list has.
    pub async fn set_zone(&self, zone: &str) -> Result<Value, String> {
        if !zone_listed(&self.zones()?, zone) {
            return Err(NOT_A_ZONE.to_owned());
        }
        let conn = Connection::system()
            .await
            .map_err(|_| NO_TIMEDATED.to_owned())?;
        let p = Self::proxy(&conn).await?;
        let r: Result<(), zbus::Error> = p.call("SetTimezone", &(zone, true)).await;
        r.map_err(|e| {
            eprintln!("pikko-settings: SetTimezone failed: {e}");
            FAILED.to_owned()
        })?;
        self.info().await
    }
}
