//! What keeps the menu bar's clock right besides the turn of the minute:
//! the time zone (systemd-timedated's `Timezone`) and waking from sleep
//! (logind's `PrepareForSleep(false)`; the minute timer runs on the
//! monotonic clock, which stops while the computer sleeps).
//!
//! timedated is bus-activated and exits when idle, so this never keeps it
//! awake: the zone is read once at start (which may start it), then only
//! when timedated itself says it changed (it is running then), and on
//! waking with `NO_AUTO_START`, so a wake-up never starts it. While it is
//! not running the clock keeps the zone it last knew.

use std::io::Read;
use std::rc::Rc;

use chrono::{DateTime, Local, NaiveTime, Utc};
use futures_util::StreamExt;
use zbus::message::Type as MessageType;
use zbus::proxy::MethodFlags;
use zbus::wire::OwnedVariant;
use zbus::{Connection, MatchRule, MessageStream, Proxy};

use crate::services::status::{Follow, system_bus_loop};

/// The one source of "now" for the colour scheme driver and the wallpaper
/// (Settings, Appearance), so a test can fake noon and midnight.
pub trait Clock {
    fn now(&self) -> DateTime<Local>;
}

/// The system's time.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Local> {
        Local::now()
    }
}

/// A clock stopped at one moment (test hooks: `PIKKO_NOW=<RFC3339>`).
#[cfg(feature = "test-hooks")]
struct FrozenClock(DateTime<Local>);

#[cfg(feature = "test-hooks")]
impl Clock for FrozenClock {
    fn now(&self) -> DateTime<Local> {
        self.0
    }
}

/// The clock the shell uses: the system's, except under test hooks with a
/// valid `PIKKO_NOW` set (then that moment, frozen).
pub fn system_clock() -> Rc<dyn Clock> {
    #[cfg(feature = "test-hooks")]
    if let Some(t) = std::env::var("PIKKO_NOW")
        .ok()
        .and_then(|v| DateTime::parse_from_rfc3339(v.trim()).ok())
    {
        return Rc::new(FrozenClock(t.with_timezone(&Local)));
    }
    Rc::new(SystemClock)
}

const TIMEZONE_FILE: &str = "/etc/timezone";
const ZONE_TABLE: &str = "/usr/share/zoneinfo/zone1970.tab";
/// The most read from either file.
const MAX_FILE: u64 = 256 * 1024;

fn read_small(path: &str) -> Option<String> {
    let mut s = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE)
        .read_to_string(&mut s)
        .ok()?;
    Some(s)
}

/// The time of day at `clock`'s now in the computer's zone, and that day's
/// sunrise and sunset there (none when the zone or its position is unknown,
/// or the sun doesn't rise or set that day). Without a known zone, the
/// local time of day.
pub fn zone_view(clock: &dyn Clock) -> (NaiveTime, Option<(NaiveTime, NaiveTime)>) {
    let now = clock.now();
    let zone = read_small(TIMEZONE_FILE).unwrap_or_default();
    let table = read_small(ZONE_TABLE).unwrap_or_default();
    pikko_syscore::sun::zone_clock(&zone, &table, now.with_timezone(&Utc))
        .unwrap_or_else(|| (now.time(), None))
}

const TIMEDATED: &str = "org.freedesktop.timedate1";
const TIMEDATED_PATH: &str = "/org/freedesktop/timedate1";
const LOGIND: &str = "org.freedesktop.login1";

/// What the clock should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockNews {
    /// The time zone to show (`None`: local time), and redraw.
    Zone(Option<String>),
    /// Redraw with the zone already known (woken, timedated not running).
    Redraw,
}

/// timedated's `Timezone`. `Err(())` when it can't be read; with `start`
/// false the bus is asked not to start timedated for it.
pub(crate) async fn timezone(conn: &Connection, start: bool) -> Result<Option<String>, ()> {
    let props = Proxy::new(
        conn,
        TIMEDATED,
        TIMEDATED_PATH,
        "org.freedesktop.DBus.Properties",
    )
    .await
    .map_err(|_| ())?;
    let flags = if start {
        MethodFlags::empty()
    } else {
        MethodFlags::NO_AUTO_START
    };
    let value: Option<OwnedVariant> = props
        .call_with_flags("Get", flags, &(TIMEDATED, "Timezone"))
        .await
        .map_err(|_| ())?;
    let zone = value
        .and_then(|v| String::try_from(v).ok())
        .filter(|z| !z.is_empty());
    Ok(zone)
}

/// Calls `send` with the time zone now, then again whenever timedated says
/// it changed or the computer wakes, for as long as `send` returns true.
/// Without a system bus it says so once and tries again with a backoff.
pub async fn watch(send: impl Fn(ClockNews) -> bool) {
    system_bus_loop("the clock's time zone and wake-ups", |conn| {
        follow(conn, &send)
    })
    .await;
}

async fn follow(conn: Connection, send: &impl Fn(ClockNews) -> bool) -> Follow {
    let rules = [
        // timedated's own change notice (sent while it runs).
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(TIMEDATED)
            .member("PropertiesChanged")
            .build(),
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .sender(LOGIND)
            .interface("org.freedesktop.login1.Manager")
            .member("PrepareForSleep")
            .build(),
    ];
    let mut streams = Vec::new();
    for r in rules {
        let Ok(r) = r else {
            return Follow::Ended { started: false };
        };
        match MessageStream::for_match_rule(r, &conn, None).await {
            Ok(s) => streams.push(s),
            Err(_) => return Follow::Ended { started: false },
        }
    }
    // At start, timedated may be started to learn the zone (once).
    if !send(ClockNews::Zone(timezone(&conn, true).await.ok().flatten())) {
        return Follow::Stop;
    }
    let mut all = futures_util::stream::select_all(streams);
    while let Some(msg) = all.next().await {
        let Ok(msg) = msg else { continue };
        let header = msg.header();
        let waking = header
            .member()
            .is_some_and(|m| m.as_str() == "PrepareForSleep");
        // Going to sleep (`true`) changes nothing; waking (`false`) does.
        if waking && msg.body().deserialize::<bool>().unwrap_or(false) {
            continue;
        }
        let news = match timezone(&conn, false).await {
            Ok(zone) => ClockNews::Zone(zone),
            // Not running: keep the zone already known.
            Err(()) => ClockNews::Redraw,
        };
        if !send(news) {
            return Follow::Stop;
        }
    }
    Follow::Ended { started: true }
}
