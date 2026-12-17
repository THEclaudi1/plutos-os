//! What `pikko-ringer` knows, and `org.pikkoos.Ringer1`, through which others ask and answer.
//!
//! A change is on the disk before the caller hears that it was made; if it can't be written it is
//! taken back and the caller is told. Stopping a sound is the exception: it always works.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate, Utc};
use pikko_apps_core::clock::keeper::{
    AlarmEdit, Answer, Book, Keeper, Machine, Refusal, Ring, Sentence, What,
};
use pikko_apps_core::clock::{Days, Now, words};
use pikko_bridge::{MissedView, RingKind, RingView, RingingView};
use rustix::time::{ClockId, clock_gettime};
use serde::Serialize;
use uuid::Uuid;
use zbus::fdo;
use zbus::object_server::SignalEmitter;

use crate::sound::Want;
use crate::store::Store;
use crate::{NAME, PATH};

pub const NOT_SAVED: &str = "Plutos couldn't save that. The disk may be full.";

/// Goes on while the computer sleeps. (Elsewhere than on Linux only tests run.)
#[cfg(target_os = "linux")]
const SINCE_START: ClockId = ClockId::Boottime;
#[cfg(not(target_os = "linux"))]
const SINCE_START: ClockId = ClockId::Monotonic;

/// Why the waiting ends early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// Something was changed, or the computer woke up.
    Look,
    Quit,
}

/// What one look at the clock came to.
#[derive(Debug)]
pub struct Look {
    /// Others have to hear about it.
    pub changed: bool,
    pub want: Want,
    /// How long until the next one.
    pub wait: Duration,
}

/// The alarms and timers, with the file they are kept in and the real clock.
pub struct Desk {
    boot: Uuid,
    inner: Mutex<Inner>,
    wake: Sender<Wake>,
}

struct Inner {
    keeper: Keeper,
    store: Store,
    /// What the file holds.
    saved: Book,
    machine: Machine,
    /// What others were last told about.
    told: Option<(Book, Vec<Ring>, Machine)>,
}

impl Inner {
    fn save(&mut self) -> io::Result<()> {
        if *self.keeper.book() != self.saved {
            self.store.save(self.keeper.book())?;
            self.saved = self.keeper.book().clone();
        }
        Ok(())
    }
}

/// What the sound is for. The newest alarm counts: one that begins is turned up even when an
/// earlier one was turned down again.
fn sound_for(rings: &[Ring]) -> Want {
    match rings.iter().filter(|r| r.is_alarm()).map(|r| r.id).max() {
        Some(newest) => Want::Alarm(newest),
        None if rings.is_empty() => Want::Nothing,
        None => Want::Timer,
    }
}

/// Everything Clock and the assistant show, names included.
#[derive(Debug, Serialize)]
pub struct State {
    pub sentence: Sentence,
    pub alarms: Vec<AlarmState>,
    pub timers: Vec<TimerState>,
}

#[derive(Debug, Serialize)]
pub struct AlarmState {
    pub id: u32,
    pub hour: u8,
    pub minute: u8,
    pub days: Days,
    pub date: Option<NaiveDate>,
    pub name: String,
    pub on: bool,
    /// "7:10", while it is snoozed.
    pub snoozed_until: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TimerState {
    pub id: u32,
    pub name: String,
    /// "10 minute timer".
    pub label: String,
    pub length_s: u32,
    pub left_ms: u64,
    /// "15:20"; `None` while it is paused.
    pub ready: Option<String>,
}

impl Desk {
    /// Reads what was kept in `dir`. `wake` ends the wait after a change.
    pub fn open(dir: PathBuf, wake: Sender<Wake>) -> Desk {
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .ok()
            .and_then(|id| id.trim().parse().ok())
            .unwrap_or_else(Uuid::new_v4);
        let store = Store::at(dir);
        let book = store.load(&now(boot));
        // A file that had to be set aside is gone, and the book says so: it differs from an empty
        // one and is written at the first look.
        let saved = if book.missed.iter().any(|m| m.what == What::File) {
            Book::default()
        } else {
            book.clone()
        };
        Desk {
            boot,
            inner: Mutex::new(Inner {
                keeper: Keeper::new(book),
                store,
                saved,
                machine: Machine::default(),
                told: None,
            }),
            wake,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks at the clock: what is due rings, and what rang long enough was missed.
    pub fn look(&self) -> Look {
        let mut d = self.lock();
        let now = now(self.boot);
        d.keeper.look(&now, &Local);
        if let Err(e) = d.save() {
            // It is tried again at the next look. Until then this one knows better than the file.
            eprintln!("pikko-ringer: the alarms can't be saved: {e}");
        }
        let changed = d.told.as_ref().is_none_or(|(book, rings, machine)| {
            book != d.keeper.book() || rings != d.keeper.rings() || *machine != d.machine
        });
        if changed {
            let told = (
                d.keeper.book().clone(),
                d.keeper.rings().to_vec(),
                d.machine,
            );
            d.told = Some(told);
        }
        Look {
            changed,
            want: sound_for(d.keeper.rings()),
            wait: Duration::from_millis(d.keeper.wait_ms(&now, &Local)),
        }
    }

    /// Makes a change, unless it is refused or can't be written down.
    fn change<T>(&self, f: impl FnOnce(&mut Keeper, &Now) -> Result<T, Refusal>) -> fdo::Result<T> {
        let mut d = self.lock();
        let before = d.keeper.clone();
        let done = f(&mut d.keeper, &now(self.boot))
            .map_err(|why| fdo::Error::Failed(why.words().to_owned()));
        if done.is_ok()
            && let Err(e) = d.save()
        {
            eprintln!("pikko-ringer: a change can't be saved: {e}");
            d.keeper = before;
            return Err(fdo::Error::Failed(NOT_SAVED.to_owned()));
        }
        drop(d);
        self.again();
        done
    }

    /// Makes a change that mustn't fail: the sound has to stop, also on a full disk.
    fn quieten(&self, f: impl FnOnce(&mut Keeper, &Now) -> Result<(), Refusal>) -> fdo::Result<()> {
        let mut d = self.lock();
        let done = f(&mut d.keeper, &now(self.boot));
        drop(d);
        self.again();
        match done {
            // Two screens may both have the button.
            Ok(()) | Err(Refusal::NotThere) => Ok(()),
            Err(why) => Err(fdo::Error::Failed(why.words().to_owned())),
        }
    }

    /// The waiting thread looks again: it saves, tells others and sets the sound.
    fn again(&self) {
        let _ = self.wake.send(Wake::Look);
    }

    fn state(&self) -> State {
        let d = self.lock();
        let now = now(self.boot);
        let at = |t: DateTime<Utc>| words::time_of(t, d.machine.h12, &Local);
        State {
            sentence: d.keeper.sentence(d.machine, &now, &Local),
            alarms: d
                .keeper
                .book()
                .alarms
                .iter()
                .map(|a| AlarmState {
                    id: a.id,
                    hour: a.hour,
                    minute: a.minute,
                    days: a.days,
                    date: a.date,
                    name: a.name.clone(),
                    on: a.on,
                    snoozed_until: a
                        .snoozed
                        .filter(|m| m.left_ms(&now) > 0)
                        .map(|m| at(m.on_the_wall(&now))),
                })
                .collect(),
            timers: d
                .keeper
                .book()
                .timers
                .iter()
                .map(|t| TimerState {
                    id: t.id,
                    name: t.name.clone(),
                    label: words::label(&What::Timer {
                        length_s: t.length_s,
                    }),
                    length_s: t.length_s,
                    left_ms: t
                        .ends
                        .map_or(t.left_ms, |m| u64::try_from(m.left_ms(&now)).unwrap_or(0)),
                    ready: t.ends.map(|m| at(m.on_the_wall(&now))),
                })
                .collect(),
        }
    }

    /// What rings and what was missed. Never with a name.
    fn ringing(&self) -> RingingView {
        let d = self.lock();
        let h12 = d.machine.h12;
        RingingView {
            rings: d
                .keeper
                .rings()
                .iter()
                .map(|r| RingView {
                    id: r.id,
                    kind: if r.is_alarm() {
                        RingKind::Alarm
                    } else {
                        RingKind::Timer
                    },
                    // A snoozed alarm keeps its own time.
                    time: match r.what {
                        What::Alarm { hour, minute } => words::time(hour, minute, h12),
                        _ => words::time_of(r.due, h12, &Local),
                    },
                    label: words::label(&r.what),
                    name: None,
                })
                .collect(),
            missed: d
                .keeper
                .book()
                .missed
                .iter()
                .map(|m| MissedView {
                    id: m.id,
                    text: words::missed(m, h12, &Local),
                })
                .collect(),
        }
    }
}

fn now(boot: Uuid) -> Now {
    let up = clock_gettime(SINCE_START);
    Now {
        wall: Utc::now(),
        boot,
        up_ms: up.tv_sec as u64 * 1000 + up.tv_nsec as u64 / 1_000_000,
    }
}

fn json(value: &impl Serialize) -> fdo::Result<String> {
    serde_json::to_string(value).map_err(|e| fdo::Error::Failed(e.to_string()))
}

/// The bus object.
pub struct Ringer(Arc<Desk>);

// Plain comments: a doc comment would end up in the description on the bus.
#[zbus::interface(name = "org.pikkoos.Ringer1")]
impl Ringer {
    // [`State`] as JSON.
    fn state(&self) -> fdo::Result<String> {
        json(&self.0.state())
    }

    // [`RingingView`] as JSON, without any name: the lock screen asks for this one only.
    fn ringing(&self) -> fdo::Result<String> {
        json(&self.0.ringing())
    }

    // The name of what rings, empty when it has none.
    fn name(&self, ring: u32) -> String {
        let d = self.0.lock();
        d.keeper.name(ring).unwrap_or_default().to_owned()
    }

    // Makes or changes an alarm, an [`AlarmEdit`] as JSON; its id.
    fn set_alarm(&self, edit: &str) -> fdo::Result<u32> {
        let edit: AlarmEdit = serde_json::from_str(edit)
            .map_err(|e| fdo::Error::InvalidArgs(format!("not an alarm: {e}")))?;
        self.0.change(|k, now| k.set_alarm(edit, now, &Local))
    }

    fn switch_alarm(&self, id: u32, on: bool) -> fdo::Result<()> {
        self.0.change(|k, now| k.switch_alarm(id, on, now, &Local))
    }

    fn delete_alarm(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, _| k.delete_alarm(id))
    }

    fn start_timer(&self, seconds: u32, name: &str) -> fdo::Result<u32> {
        self.0.change(|k, now| k.start_timer(seconds, name, now))
    }

    fn pause_timer(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, now| k.pause_timer(id, now))
    }

    fn resume_timer(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, now| k.resume_timer(id, now))
    }

    fn stop_timer(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, _| k.stop_timer(id))
    }

    // `how`: "stop", "snooze" or "add_minute".
    fn answer(&self, ring: u32, how: &str) -> fdo::Result<()> {
        let answer = match how {
            "stop" => Answer::Stop,
            "snooze" => Answer::Snooze,
            "add_minute" => Answer::AddMinute,
            _ => return Err(fdo::Error::InvalidArgs("not an answer".to_owned())),
        };
        self.0.quieten(|k, now| k.answer(ring, answer, now))
    }

    // OK on the quiet card, for the ones it showed.
    fn dismiss(&self, missed: Vec<u32>) -> fdo::Result<()> {
        self.0.quieten(|k, _| {
            k.dismiss(&missed);
            Ok(())
        })
    }

    // Whether the computer should stay awake for what is coming.
    fn keep_awake(&self, on_battery: bool) -> bool {
        let d = self.0.lock();
        d.keeper.keep_awake(on_battery, &now(self.0.boot), &Local)
    }

    // What the desktop knows about this computer; the sentences follow it.
    fn set_machine(&self, h12: bool, battery_sleeps: bool, lid_sleeps: bool) {
        self.0.lock().machine = Machine {
            h12,
            battery_sleeps,
            lid_sleeps,
        };
        self.0.again();
    }

    // Something in here is different now.
    #[zbus(signal)]
    pub async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Answers on the session bus from now on. An error when another one does already: two would write
/// the same file. (Unless told otherwise, zbus takes the name away from whoever has it.)
pub async fn serve(desk: Arc<Desk>) -> zbus::Result<SignalEmitter<'static>> {
    let conn = zbus::connection::Builder::session()
        .name(NAME)
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .serve_at(PATH, Ringer(desk))
        .build()
        .await?;
    SignalEmitter::new(&conn, PATH).map(SignalEmitter::into_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pikko_apps_core::clock::keeper::Source;

    fn ring(id: u32, source: Source) -> Ring {
        Ring {
            id,
            source,
            what: What::Timer { length_s: 60 },
            due: Utc::now(),
            began_ms: 0,
        }
    }

    #[test]
    fn the_sound_is_for_the_newest_alarm() {
        assert_eq!(sound_for(&[]), Want::Nothing);
        assert_eq!(sound_for(&[ring(4, Source::Timer(1))]), Want::Timer);
        let rings = [
            ring(4, Source::Timer(1)),
            ring(9, Source::Alarm(2)),
            ring(7, Source::Alarm(3)),
        ];
        assert_eq!(sound_for(&rings), Want::Alarm(9));
    }
}
