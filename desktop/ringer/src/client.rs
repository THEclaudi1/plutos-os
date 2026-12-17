//! For the programs that show what the ringer keeps and pass on what a person does: the desktop
//! and the lock screen (what rings), and Clock (everything).
//!
//! The ringer may be slow, gone or about to start again. Nothing here waits for it longer than
//! [`ANSWER_WITHIN`], and without it nothing rings.

use std::thread;
use std::time::{Duration, Instant};

use futures_util::stream::{self, StreamExt};
use pikko_apps_core::clock::keeper::AlarmEdit;
use pikko_bridge::{Call, RingAnswer, RingKind, RingingView};
use serde::de::DeserializeOwned;
use zbus::{connection, fdo};

use crate::service::State;

const ANSWER_WITHIN: Duration = Duration::from_secs(2);
/// What a page says when the ringer didn't take its answer.
const NOT_TAKEN: &str = "That didn't work. Try again.";
/// What Clock says when there is no ringer to make a change.
const NO_ANSWER: &str = "Alarms aren't working right now.";
/// What a row says whose alarm was changed after it was drawn.
const CHANGED: &str = "That one was changed. Choose “Change” to see it.";
/// How soon the bus is tried again after it went away, and the longest wait between tries.
const SOON: Duration = Duration::from_millis(500);
const LATE: Duration = Duration::from_secs(30);
/// How often a ringer that is there but doesn't answer is asked, before it counts as gone.
const TRIES: u32 = 5;

#[zbus::proxy(
    interface = "org.pikkoos.Ringer1",
    default_service = "org.pikkoos.Ringer1",
    default_path = "/org/pikkoos/Ringer1"
)]
pub trait Ringer {
    fn state(&self) -> zbus::Result<String>;
    fn say(&self, said: &str) -> zbus::Result<u32>;
    fn set_alarm(&self, edit: &str) -> zbus::Result<u32>;
    fn switch_alarm(&self, id: u32, on: bool) -> zbus::Result<()>;
    fn delete_alarm(&self, id: u32) -> zbus::Result<()>;
    fn start_timer(&self, seconds: u32, name: &str) -> zbus::Result<u32>;
    fn pause_timer(&self, id: u32) -> zbus::Result<()>;
    fn resume_timer(&self, id: u32) -> zbus::Result<()>;
    fn stop_timer(&self, id: u32) -> zbus::Result<()>;
    fn put_back(&self, id: u32) -> zbus::Result<()>;
    fn hear(&self) -> zbus::Result<()>;
    fn name(&self, ring: u32) -> zbus::Result<String>;
    fn answer(&self, ring: u32, how: &str) -> zbus::Result<()>;
    fn dismiss(&self, missed: &[u32]) -> zbus::Result<()>;
    fn keep_awake(&self, on_battery: bool) -> zbus::Result<bool>;
    fn set_machine(&self, h12: bool, battery_sleeps: bool, lid_sleeps: bool) -> zbus::Result<()>;
    #[zbus(signal)]
    fn changed(&self) -> zbus::Result<()>;
}

async fn ringer() -> zbus::Result<RingerProxy<'static>> {
    let conn = connection::Builder::session()
        .method_timeout(ANSWER_WITHIN)
        .build()
        .await?;
    RingerProxy::new(&conn).await
}

/// Passes on what a page answered: Stop, Snooze, Add a minute or OK. The error is in words for
/// that page; `who` is for the log.
pub async fn take(who: &str, call: Call) -> Result<(), &'static str> {
    let taken = match call {
        Call::RingerAnswer { id, answer: how } => answer(id, how).await,
        Call::RingerDismiss { ids } => dismiss(&ids).await,
        _ => return Err(NOT_TAKEN),
    };
    taken.map_err(|e| {
        eprintln!("{who}: the ringer didn't take an answer: {e}");
        NOT_TAKEN
    })
}

/// Stop, Snooze or Add a minute. One that has stopped already is no error.
async fn answer(ring: u32, answer: RingAnswer) -> zbus::Result<()> {
    let how = match answer {
        RingAnswer::Stop => "stop",
        RingAnswer::Snooze => "snooze",
        RingAnswer::AddMinute => "add_minute",
    };
    ringer().await?.answer(ring, how).await
}

/// OK on the quiet card, for the ones it showed.
async fn dismiss(missed: &[u32]) -> zbus::Result<()> {
    ringer().await?.dismiss(missed).await
}

/// The name of what rings. Not for the lock screen.
pub async fn name(ring: u32) -> Option<String> {
    let name = ringer().await.ok()?.name(ring).await.ok()?;
    Some(name).filter(|n| !n.is_empty())
}

/// Whether the computer should stay awake. Without an answer it sleeps as it always did.
pub async fn keep_awake(on_battery: bool) -> bool {
    match ringer().await {
        Ok(r) => r.keep_awake(on_battery).await.unwrap_or(false),
        Err(_) => false,
    }
}

pub async fn set_machine(h12: bool, battery_sleeps: bool, lid_sleeps: bool) -> zbus::Result<()> {
    ringer()
        .await?
        .set_machine(h12, battery_sleeps, lid_sleeps)
        .await
}

/// A change that was asked for in Clock. The error is in words for the person: the ringer's own
/// when it refused, else that there is none.
async fn change<T>(
    what: impl AsyncFnOnce(RingerProxy<'static>) -> zbus::Result<T>,
) -> Result<T, String> {
    let done = match ringer().await {
        Ok(ringer) => what(ringer).await,
        Err(e) => Err(e),
    };
    done.map_err(|e| match e {
        zbus::Error::MethodError(name, Some(words), _)
            if matches!(
                name.as_str(),
                "org.freedesktop.DBus.Error.Failed" | "org.freedesktop.DBus.Error.InvalidArgs"
            ) =>
        {
            words
        }
        e => {
            eprintln!("the ringer didn't make a change: {e}");
            NO_ANSWER.to_owned()
        }
    })
}

/// Does what a typed sentence asks for; the id of the new alarm or timer.
pub async fn say(said: &str) -> Result<u32, String> {
    change(async |r| r.say(said).await).await
}

/// Makes an alarm, or changes one; its id.
pub async fn set_alarm(edit: &AlarmEdit) -> Result<u32, String> {
    let edit = serde_json::to_string(edit).map_err(|e| e.to_string())?;
    change(async |r| r.set_alarm(&edit).await).await
}

pub async fn switch_alarm(id: u32, on: bool) -> Result<(), String> {
    change(async |r| r.switch_alarm(id, on).await).await
}

pub async fn delete_alarm(id: u32) -> Result<(), String> {
    change(async |r| r.delete_alarm(id).await).await
}

/// Starts a timer; its id.
pub async fn start_timer(seconds: u32, name: &str) -> Result<u32, String> {
    change(async |r| r.start_timer(seconds, name).await).await
}

pub async fn pause_timer(id: u32) -> Result<(), String> {
    change(async |r| r.pause_timer(id).await).await
}

pub async fn resume_timer(id: u32) -> Result<(), String> {
    change(async |r| r.resume_timer(id).await).await
}

pub async fn stop_timer(id: u32) -> Result<(), String> {
    change(async |r| r.stop_timer(id).await).await
}

/// Switches off the alarm, or stops the timer, that a row shows as `title` ("7:00", "10 minute
/// timer"). The row can be old and its number another one's by now, so this looks first. False when
/// there is no such one any more.
pub async fn turn_off(kind: RingKind, id: u32, title: &str) -> Result<bool, String> {
    let state = change(async |r| r.state().await).await?;
    let state: State = serde_json::from_str(&state).map_err(|e| {
        eprintln!("the ringer's state can't be read: {e}");
        NO_ANSWER.to_owned()
    })?;
    match title_now(&state, kind, id) {
        None => return Ok(false),
        Some(now) if now != title => return Err(CHANGED.to_owned()),
        Some(_) => {}
    }
    match kind {
        RingKind::Alarm => switch_alarm(id, false).await?,
        RingKind::Timer => stop_timer(id).await?,
    }
    Ok(true)
}

/// What the row of this alarm or timer says now.
fn title_now(state: &State, kind: RingKind, id: u32) -> Option<&str> {
    match kind {
        RingKind::Alarm => {
            let alarm = state.alarms.iter().find(|a| a.id == id)?;
            Some(&alarm.time)
        }
        RingKind::Timer => {
            let timer = state.timers.iter().find(|t| t.id == id)?;
            Some(&timer.label)
        }
    }
}

/// Undo, for the alarm or timer that was deleted last.
pub async fn put_back(id: u32) -> Result<(), String> {
    change(async |r| r.put_back(id).await).await
}

/// Plays the chime once.
pub async fn hear() -> Result<(), String> {
    change(async |r| r.hear().await).await
}

/// What can be followed.
pub trait Said: DeserializeOwned {
    /// The ringer's method that says it, as JSON.
    const METHOD: &'static str;
}

/// What rings, without names.
impl Said for RingingView {
    const METHOD: &'static str = "Ringing";
}

/// Everything, for Clock.
impl Said for State {
    const METHOD: &'static str = "State";
}

/// What the ringer says, on a thread of its own: now and after each change, for as long as `tell`
/// returns true. When the ringer is gone nothing rings; while it is only slow, what it said last
/// stays. `who` is for the log.
pub fn follow<T: Said>(who: &'static str, tell: impl Fn(Told<T>) -> bool + Send + 'static) {
    let run = move || {
        let mut wait = SOON;
        loop {
            let began = Instant::now();
            match zbus::block_on(watch(&tell)) {
                Ok(()) => return,
                Err(e) => eprintln!("{who}: can't hear the ringer: {e}"),
            }
            if !tell(Told::Gone) {
                return;
            }
            if began.elapsed() > LATE {
                wait = SOON;
            }
            thread::sleep(wait);
            wait = (wait * 2).min(LATE);
        }
    };
    if let Err(e) = thread::Builder::new()
        .name("ringer-watch".to_owned())
        .spawn(run)
    {
        eprintln!("{who}: can't follow the ringer: {e}");
    }
}

/// What [`follow`] tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told<T> {
    /// The ringer has (again) begun to answer. It doesn't know about this computer yet
    /// ([`set_machine`]).
    Here,
    Says(T),
    Gone,
}

/// Until nobody listens any more. An error when the bus goes away.
async fn watch<T: Said>(tell: &impl Fn(Told<T>) -> bool) -> zbus::Result<()> {
    let ringer = ringer().await?;
    let changed = ringer.receive_changed().await?.map(|_| true);
    let owner = ringer.inner().receive_owner_changed().await?;
    // Whether there is a ringer to ask, each time something happened to it.
    let mut news = stream::select(changed, owner.map(|o| o.is_some()));
    let mut here = false;
    loop {
        let view = ask(&ringer).await?;
        if view.is_some() && !here && !tell(Told::Here) {
            return Ok(());
        }
        here = view.is_some();
        if !tell(view.map_or(Told::Gone, Told::Says)) {
            return Ok(());
        }
        loop {
            match news.next().await {
                Some(true) => break,
                // It left. Asking would start it again, which is the session's job.
                Some(false) => {
                    here = false;
                    if !tell(Told::Gone) {
                        return Ok(());
                    }
                }
                None => return Err(zbus::Error::Failure("the bus is gone".to_owned())),
            }
        }
    }
}

/// What it says now, or `None` when there is no ringer. The first call also starts one that isn't
/// running. On a computer that has just started or woken it may take its time, so one that is
/// there is asked again: the next change may be a long way off.
async fn ask<T: Said>(ringer: &RingerProxy<'_>) -> zbus::Result<Option<T>> {
    let (bus, name) = (ringer.inner().connection(), ringer.inner().destination());
    let mut tries = 0;
    loop {
        let said: zbus::Result<String> = ringer.inner().call(T::METHOD, &()).await;
        let e = match said {
            Ok(said) => return Ok(serde_json::from_str(&said).ok()),
            Err(e) => e,
        };
        let there = fdo::DBusProxy::new(bus).await?;
        if !there.name_has_owner(name.clone()).await? {
            return Ok(None);
        }
        tries += 1;
        if tries == TRIES {
            return Err(e);
        }
        // Nothing else runs on this thread.
        thread::sleep(SOON);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_known_by_its_number_its_kind_and_its_title() {
        let state = include_str!("../../../core/pikko-agent/tests/data/ringer/state.json");
        let state: State = serde_json::from_str(state).expect("a state");
        let now = |kind, id| title_now(&state, kind, id);
        assert_eq!(now(RingKind::Alarm, 3), Some("7:00"));
        assert_eq!(now(RingKind::Alarm, 5), Some("9:30"));
        assert_eq!(now(RingKind::Timer, 6), Some("10 minute timer"));
        assert_eq!(now(RingKind::Timer, 3), None);
        assert_eq!(now(RingKind::Alarm, 6), None);
        assert_eq!(now(RingKind::Alarm, 99), None);
    }
}
