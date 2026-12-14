//! Now playing, from MPRIS (`org.mpris.MediaPlayer2.*` on the session bus).
//!
//! The shell watches every name under that prefix (at most
//! [`MAX_PLAYERS`]), reads each player's status, track and what it allows,
//! and sends the one the bar shows (`pikko_shell_core::background::
//! choose_player`: playing beats paused, the most recent wins, stopped has
//! no item) whenever it or what it shows changes. The buttons of the
//! bar's popover come back as [`Cmd`]s and go to that player's own MPRIS
//! methods; the page never names a player.
//!
//! A player is an outside program: each of its answers has a deadline,
//! its texts are made plain later (`media_view`), and a player that
//! answers badly is left out, not retried in a loop.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::future::{Either, join_all};
use futures_util::{FutureExt, StreamExt};
use gtk4::glib;
use pikko_shell_core::background::{
    MAX_PLAYERS, PlayStatus, PlayerSnapshot, Recency, choose_player,
};
use zbus::OwnedVariant as OwnedValue;
use zbus::message::Type as MessageType;
use zbus::proxy::CacheProperties;
use zbus::{Connection, MatchRule, MessageStream};

use super::busutil::{ANSWER_WITHIN, Outcome, session_loop, timeout};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
/// How long to wait for more changes before reading again (a player sends
/// a burst when a track changes).
const SETTLE: Duration = Duration::from_millis(150);

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait Root {
    fn raise(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn identity(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn desktop_entry(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn can_raise(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait Player {
    fn previous(&self) -> zbus::Result<()>;
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn playback_status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn metadata(&self) -> zbus::Result<HashMap<String, OwnedValue>>;
    #[zbus(property)]
    fn can_play(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_pause(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_go_next(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn can_go_previous(&self) -> zbus::Result<bool>;
}

/// A button of the popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Previous,
    PlayPause,
    Next,
    Raise,
}

/// The player the bar shows, as read (nothing cleaned yet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub player: PlayerSnapshot,
    /// `DesktopEntry`, as the player gave it (the host checks it before
    /// use).
    pub desktop_entry: String,
}

/// Follows the players for as long as `send` returns true; calls it with
/// the one the bar shows (`None`: no player is playing or paused) now and
/// on each change. `cmds` brings the popover's buttons.
pub async fn run(send: impl Fn(Option<Found>) -> bool, cmds: async_channel::Receiver<Cmd>) {
    session_loop("now playing", |conn| follow(conn, &send, &cmds)).await;
}

async fn follow(
    conn: Connection,
    send: &impl Fn(Option<Found>) -> bool,
    cmds: &async_channel::Receiver<Cmd>,
) -> Outcome {
    let Ok(bus) = zbus::fdo::DBusProxy::new(&conn).await else {
        return Outcome::Ended { started: false };
    };
    let Ok(owners) = bus.receive_name_owner_changed().await else {
        return Outcome::Ended { started: false };
    };
    let Ok(rule) = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path("/org/mpris/MediaPlayer2")
        .build()
    else {
        return Outcome::Ended { started: false };
    };
    let Ok(props) = MessageStream::for_match_rule(rule, &conn, None).await else {
        return Outcome::Ended { started: false };
    };
    // Either kind of change means "read again".
    let mut changes = futures_util::stream::select(owners.map(|_| ()), props.map(|_| ()));
    let mut recency = Recency::default();
    let mut shown: Option<Found> = None;
    let mut first = true;
    loop {
        let found = read_all(&conn, &mut recency).await;
        if first || found != shown {
            first = false;
            shown = found.clone();
            if !send(found) {
                return Outcome::Stop;
            }
        }
        // Wait for a change or a button.
        let wake =
            futures_util::future::select(Box::pin(changes.next()), Box::pin(cmds.recv())).await;
        match wake {
            Either::Left((None, _)) => return Outcome::Ended { started: true },
            Either::Left((Some(()), _)) => {
                // Let a burst settle, then read once.
                glib::timeout_future(SETTLE).await;
                while changes.next().now_or_never().flatten().is_some() {}
            }
            Either::Right((Ok(cmd), _)) => {
                if let Some(f) = &shown {
                    press(&conn, &f.player.bus, cmd).await;
                }
            }
            Either::Right((Err(_), _)) => return Outcome::Stop,
        }
    }
}

/// Presses a button on the player at `bus`; a refusal is logged, not shown
/// (the popover has already closed over what the player does next).
async fn press(conn: &Connection, bus: &str, cmd: Cmd) {
    let result = timeout(ANSWER_WITHIN, async {
        match cmd {
            Cmd::Raise => {
                let p = RootProxy::builder(conn)
                    .destination(bus.to_owned())
                    .cache_properties(CacheProperties::No)
                    .build()
                    .await?;
                p.raise().await
            }
            other => {
                let p = PlayerProxy::builder(conn)
                    .destination(bus.to_owned())
                    .cache_properties(CacheProperties::No)
                    .build()
                    .await?;
                match other {
                    Cmd::Previous => p.previous().await,
                    Cmd::PlayPause => p.play_pause().await,
                    _ => p.next().await,
                }
            }
        }
    })
    .await;
    match result {
        Some(Ok(())) => {}
        Some(Err(e)) => eprintln!("pikko-shell: player {cmd:?}: {e}"),
        None => eprintln!("pikko-shell: player {cmd:?}: no answer"),
    }
}

/// Every player's state now, and which one the bar shows.
async fn read_all(conn: &Connection, recency: &mut Recency) -> Option<Found> {
    let names = match zbus::fdo::DBusProxy::new(conn).await {
        Ok(b) => b.list_names().await.unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let mut buses: Vec<String> = names
        .iter()
        .map(|n| n.as_str())
        .filter(|n| n.starts_with(PREFIX))
        .map(str::to_owned)
        .collect();
    buses.sort();
    buses.truncate(MAX_PLAYERS);
    recency.retain(&buses.iter().map(String::as_str).collect::<Vec<_>>());
    let reads = join_all(
        buses
            .iter()
            .map(|b| async move { timeout(ANSWER_WITHIN, read_one(conn, b)).await.flatten() }),
    )
    .await;
    let mut found: Vec<Found> = reads.into_iter().flatten().collect();
    for f in &mut found {
        f.player.seq = recency.update(&f.player.bus, f.player.status);
    }
    let players: Vec<PlayerSnapshot> = found.iter().map(|f| f.player.clone()).collect();
    choose_player(&players).map(|i| found.swap_remove(i))
}

/// One player, or `None` when it doesn't answer like an MPRIS player.
async fn read_one(conn: &Connection, bus: &str) -> Option<Found> {
    let player = PlayerProxy::builder(conn)
        .destination(bus.to_owned())
        .build()
        .await
        .ok()?;
    let status = PlayStatus::parse(&player.playback_status().await.ok()?)?;
    let meta = player.metadata().await.unwrap_or_default();
    let title = meta
        .get("xesam:title")
        .and_then(string_of)
        .unwrap_or_default();
    let artists = meta.get("xesam:artist").map(strings_of).unwrap_or_default();
    let root = RootProxy::builder(conn)
        .destination(bus.to_owned())
        .build()
        .await
        .ok()?;
    let identity = root.identity().await.unwrap_or_default();
    let desktop_entry = root.desktop_entry().await.unwrap_or_default();
    Some(Found {
        player: PlayerSnapshot {
            bus: bus.to_owned(),
            status,
            title,
            artists,
            identity,
            can_play: player.can_play().await.unwrap_or(false),
            can_pause: player.can_pause().await.unwrap_or(false),
            can_next: player.can_go_next().await.unwrap_or(false),
            can_previous: player.can_go_previous().await.unwrap_or(false),
            can_raise: root.can_raise().await.unwrap_or(false),
            has_desktop_entry: !desktop_entry.is_empty(),
            seq: 0,
        },
        desktop_entry,
    })
}

/// A string-valued metadata entry.
fn string_of(v: &OwnedValue) -> Option<String> {
    <&str>::try_from(v).ok().map(str::to_owned)
}

/// `xesam:artist`: a list of strings, though some players send one string.
fn strings_of(v: &OwnedValue) -> Vec<String> {
    match v.try_clone().ok().map(Vec::<String>::try_from) {
        Some(Ok(list)) => list,
        _ => string_of(v).into_iter().collect(),
    }
}
