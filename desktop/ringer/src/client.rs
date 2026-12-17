//! For the programs that show what rings and pass on the answer: the desktop and the lock screen.
//!
//! The ringer may be slow, gone or about to start again. Nothing here waits for it longer than
//! [`ANSWER_WITHIN`], and without it nothing rings. A change is the exception: the ringer writes it
//! down before it answers, and a disk can be slow.

use std::thread;
use std::time::{Duration, Instant};

use futures_util::stream::{self, StreamExt};
use pikko_bridge::{Call, RingAnswer, RingingView};
use zbus::{connection, fdo};

const ANSWER_WITHIN: Duration = Duration::from_secs(2);
const CHANGE_WITHIN: Duration = Duration::from_secs(20);
/// What a page says when the ringer didn't take its answer.
const NOT_TAKEN: &str = "That didn't work. Try again.";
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
    fn ringing(&self) -> zbus::Result<String>;
    fn name(&self, ring: u32) -> zbus::Result<String>;
    fn answer(&self, ring: u32, how: &str) -> zbus::Result<()>;
    fn dismiss(&self, missed: &[u32]) -> zbus::Result<()>;
    fn keep_awake(&self, on_battery: bool) -> zbus::Result<bool>;
    fn set_machine(&self, h12: bool, battery_sleeps: bool, lid_sleeps: bool) -> zbus::Result<()>;
    #[zbus(signal)]
    fn changed(&self) -> zbus::Result<()>;
}

async fn ringer(within: Duration) -> zbus::Result<RingerProxy<'static>> {
    let conn = connection::Builder::session()
        .method_timeout(within)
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

/// Stop, Snooze or Add a minute. To stop one that has stopped already is no error.
async fn answer(ring: u32, answer: RingAnswer) -> zbus::Result<()> {
    let how = match answer {
        RingAnswer::Stop => "stop",
        RingAnswer::Snooze => "snooze",
        RingAnswer::AddMinute => "add_minute",
    };
    ringer(CHANGE_WITHIN).await?.answer(ring, how).await
}

/// OK on the quiet card, for the ones it showed.
async fn dismiss(missed: &[u32]) -> zbus::Result<()> {
    ringer(CHANGE_WITHIN).await?.dismiss(missed).await
}

/// The name of what rings, empty if it has none; `None` without an answer. Not for the lock screen.
pub async fn name(ring: u32) -> Option<String> {
    ringer(ANSWER_WITHIN).await.ok()?.name(ring).await.ok()
}

/// Whether the computer should stay awake; `None` without an answer.
pub async fn keep_awake(on_battery: bool) -> Option<bool> {
    let ringer = ringer(ANSWER_WITHIN).await.ok()?;
    ringer.keep_awake(on_battery).await.ok()
}

pub async fn set_machine(h12: bool, battery_sleeps: bool, lid_sleeps: bool) -> zbus::Result<()> {
    ringer(CHANGE_WITHIN)
        .await?
        .set_machine(h12, battery_sleeps, lid_sleeps)
        .await
}

/// What the ringer says, on a thread of its own: now and after each change, for as long as `tell`
/// returns true. When the ringer is gone nothing rings; while it is only slow, what it said last
/// stays. `who` is for the log.
pub fn follow(who: &'static str, tell: impl Fn(Told) -> bool + Send + 'static) {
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
pub enum Told {
    /// The ringer has (again) begun to answer. It doesn't know about this computer yet
    /// ([`set_machine`]).
    Here,
    Ringing(RingingView),
    Gone,
}

/// Until nobody listens any more. An error when the bus goes away.
async fn watch(tell: &impl Fn(Told) -> bool) -> zbus::Result<()> {
    let ringer = ringer(ANSWER_WITHIN).await?;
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
        if !tell(view.map_or(Told::Gone, Told::Ringing)) {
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

/// What rings now, or `None` when there is no ringer. The first call also starts one that isn't
/// running. On a computer that has just started or woken it may take its time, so one that is
/// there is asked again: the next change may be a long way off.
async fn ask(ringer: &RingerProxy<'_>) -> zbus::Result<Option<RingingView>> {
    let (bus, name) = (ringer.inner().connection(), ringer.inner().destination());
    let mut tries = 0;
    loop {
        let e = match ringer.ringing().await {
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
