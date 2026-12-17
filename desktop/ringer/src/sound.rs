//! The chime, and turning the sound up for an alarm that nobody would hear.
//!
//! A thread of its own runs two programs, with fixed arguments and never through a shell:
//!
//! - `pw-play --volume <gain> <chime>`, started anew for each three seconds, a little louder each
//!   time, so it plays wherever sound plays at that moment;
//! - `wpctl inspect @DEFAULT_AUDIO_SINK@`, whose first line has the output's number, and
//!   `wpctl get-volume | set-volume | set-mute <number>`.
//!
//! Before each chime of an alarm it looks which output that is. One it hasn't seen yet is turned
//! up once, so headphones that are taken off don't leave the alarm to a muted speaker; what a
//! person then does to the level is theirs.
//!
//! What the level was is written to `sound.json` before it is changed. So a ringer that dies in
//! the middle finds the note when it starts again and puts the level back.
//!
//! "Hear it" in Clock plays one chime, all of it, and turns the sound up as an alarm does. What
//! really rings comes first.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pikko_apps_core::private;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const GROWS_MS: u64 = 30_000;
const QUIETEST_DB: f64 = -24.0;
/// Below this an alarm isn't heard, and this is what it is turned up to.
const TOO_LOW: u8 = 35;
const MIDDLE: u8 = 50;
/// Some sound cards know only steps: a level that is this close to the one it was set to is that.
const STEP: u8 = 2;
const DEFAULT_OUTPUT: &str = "@DEFAULT_AUDIO_SINK@";
const NOTE: &str = "sound.json";

/// How often it looks whether the chime has ended, while something rings.
const TICK: Duration = Duration::from_millis(50);
/// A player that fails at once isn't started more often than this.
const START_EVERY: Duration = Duration::from_secs(1);
const TOOL_TAKES: Duration = Duration::from_secs(2);
/// The sound system may start after the ringer: how often and how long a level waits for it.
const TRY_AGAIN: Duration = Duration::from_secs(5);
const TRIES: u32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Nothing,
    Timer,
    Alarm,
    /// One chime, to hear what an alarm is like. It ends by itself.
    Sample,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub percent: u8,
    pub muted: bool,
}

/// How loud the chime is this long after it began: from a whisper to all of it.
pub fn gain(elapsed_ms: u64) -> f64 {
    let grown = elapsed_ms.min(GROWS_MS) as f64 / GROWS_MS as f64;
    10f64.powf(QUIETEST_DB * (1.0 - grown) / 20.0)
}

/// What the sound is turned to for an alarm; `None` when it is heard as it is.
pub fn raised(now: Level) -> Option<Level> {
    (now.muted || now.percent < TOO_LOW).then_some(Level {
        percent: MIDDLE,
        muted: false,
    })
}

/// Whether a level that was set to `to` is still that.
fn same(now: Level, to: Level) -> bool {
    now.muted == to.muted && now.percent.abs_diff(to.percent) <= STEP
}

/// The level in what `wpctl get-volume` says ("Volume: 0.40 [MUTED]").
fn level_in(said: &str) -> Option<Level> {
    let mut words = said.trim().strip_prefix("Volume:")?.split_whitespace();
    let part: f64 = words.next()?.parse().ok()?;
    if !part.is_finite() || part < 0.0 {
        return None;
    }
    Some(Level {
        percent: (part * 100.0).round().min(250.0) as u8,
        muted: words.any(|w| w == "[MUTED]"),
    })
}

/// The number in the first line of `wpctl inspect` ("id 57, type PipeWire:Interface:Node").
fn number_in(said: &str) -> Option<String> {
    let rest = said.trim_start().strip_prefix("id ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

/// The programs and the sound file.
#[derive(Debug, Clone)]
pub struct Tools {
    pub play: PathBuf,
    pub ctl: PathBuf,
    pub chime: PathBuf,
}

/// What was changed and has to be put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    /// The number of the output, good until the computer starts again.
    output: String,
    boot: Uuid,
    was: Level,
}

/// The thread that makes the sound. Dropping it stops the sound and puts the level back.
pub struct Sound {
    tell: Option<Sender<Want>>,
    thread: Option<JoinHandle<()>>,
}

impl Sound {
    /// `dir` is where the note is kept, `boot` which start of the computer this is.
    pub fn start(tools: Tools, dir: PathBuf, boot: Uuid) -> Sound {
        let (tell, told) = channel();
        let player = Player {
            tools,
            note: read_note(&dir),
            dir,
            boot,
            tries: 0,
            heard: None,
            playing: None,
            started: None,
        };
        let thread = thread::Builder::new()
            .name("ringer-sound".to_owned())
            .spawn(move || player.run(&told))
            .map_err(|e| eprintln!("pikko-ringer: no sound: {e}"))
            .ok();
        Sound {
            tell: Some(tell),
            thread,
        }
    }

    pub fn want(&self, want: Want) {
        if let Some(tell) = &self.tell {
            let _ = tell.send(want);
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.tell = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Player {
    tools: Tools,
    dir: PathBuf,
    boot: Uuid,
    note: Option<Note>,
    /// How often putting the level back has failed.
    tries: u32,
    /// The output this alarm is heard from: nothing more is done to its level.
    heard: Option<String>,
    playing: Option<Child>,
    started: Option<Instant>,
}

impl Player {
    fn run(mut self, told: &Receiver<Want>) {
        let mut want = Want::Nothing;
        let mut since = Instant::now();
        // A ringer that died while it rang leaves the sound up.
        self.put_back();
        loop {
            let next = match want {
                Want::Nothing if self.note.is_none() => {
                    told.recv().map_err(|_| RecvTimeoutError::Disconnected)
                }
                Want::Nothing => told.recv_timeout(TRY_AGAIN),
                Want::Timer | Want::Alarm | Want::Sample => told.recv_timeout(TICK),
            };
            match next {
                Ok(new) if new == want => {}
                Ok(Want::Sample) if want != Want::Nothing => {}
                Ok(Want::Nothing) if want == Want::Sample => {}
                Ok(new) => {
                    // An alarm begins quietly, also when a timer rang before it.
                    if matches!(want, Want::Nothing | Want::Sample) || new == Want::Alarm {
                        since = Instant::now();
                        self.hush();
                    }
                    match new {
                        Want::Alarm | Want::Sample => self.heard = None,
                        Want::Timer => self.put_back(),
                        Want::Nothing => {
                            self.hush();
                            self.put_back();
                        }
                    }
                    want = new;
                }
                Err(RecvTimeoutError::Timeout) if want == Want::Nothing => self.put_back(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.hush();
                    self.put_back();
                    return;
                }
            }
            if want != Want::Nothing && !self.keep_playing(want, since) {
                self.hush();
                self.put_back();
                want = Want::Nothing;
            }
        }
    }

    /// Starts the chime when none is playing. False when that was all.
    fn keep_playing(&mut self, want: Want, since: Instant) -> bool {
        if let Some(child) = &mut self.playing {
            if matches!(child.try_wait(), Ok(None)) {
                return true;
            }
            self.playing = None;
        }
        if want == Want::Sample && self.started.is_some() {
            return false;
        }
        if self.started.is_some_and(|t| t.elapsed() < START_EVERY) {
            return true;
        }
        self.started = Some(Instant::now());
        let gain = match want {
            Want::Sample => 1.0,
            _ => gain(since.elapsed().as_millis() as u64),
        };
        if want != Want::Timer {
            self.turn_up();
        }
        self.playing = Command::new(&self.tools.play)
            .arg("--volume")
            .arg(format!("{gain:.3}"))
            .arg(&self.tools.chime)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| eprintln!("pikko-ringer: the chime can't be played: {e}"))
            .ok();
        true
    }

    fn hush(&mut self) {
        if let Some(mut child) = self.playing.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.started = None;
    }

    /// Turns the sound up when an alarm wouldn't be heard, and notes what it was.
    fn turn_up(&mut self) {
        let output = self
            .ctl(&["inspect", DEFAULT_OUTPUT])
            .and_then(|said| number_in(&said))
            .unwrap_or_else(|| DEFAULT_OUTPUT.to_owned());
        if self.heard.as_ref() == Some(&output) || self.level(&output).is_none() {
            return; // Nothing to do, or the sound system doesn't answer yet.
        }
        // What was turned up before isn't used any more. If it is gone it can't be put back.
        self.put_back();
        self.forget();
        let Some(was) = self.level(&output) else {
            return;
        };
        self.heard = Some(output.clone());
        let Some(to) = raised(was) else {
            return;
        };
        let note = Note {
            output,
            boot: self.boot,
            was,
        };
        // Without the note a crash leaves the sound up. An alarm nobody hears is worse.
        if let Err(e) = serde_json::to_vec(&note)
            .map_err(std::io::Error::from)
            .and_then(|text| private::write(&self.dir.join(NOTE), &text))
        {
            eprintln!("pikko-ringer: the sound level can't be noted: {e}");
        }
        self.set(&note.output, to);
        self.note = Some(note);
    }

    /// Puts the level back, unless someone has changed it since.
    fn put_back(&mut self) {
        let Some(note) = &self.note else {
            return;
        };
        let output = if note.boot == self.boot {
            note.output.clone()
        } else {
            DEFAULT_OUTPUT.to_owned()
        };
        let was = note.was;
        match self.level(&output) {
            Some(now) if raised(was).is_some_and(|to| same(now, to)) => self.set(&output, was),
            Some(_) => {}
            // The sound system isn't there yet, or the output is gone for good.
            None if self.tries < TRIES => {
                self.tries += 1;
                return;
            }
            None => {}
        }
        self.forget();
    }

    fn forget(&mut self) {
        self.tries = 0;
        if self.note.take().is_some() {
            let _ = fs::remove_file(self.dir.join(NOTE));
        }
    }

    fn level(&self, output: &str) -> Option<Level> {
        level_in(&self.ctl(&["get-volume", output])?)
    }

    fn set(&self, output: &str, to: Level) {
        let percent = format!("{}%", to.percent);
        let volume = ["set-volume", output, percent.as_str(), "-l", "1.0"];
        let mute = ["set-mute", output, if to.muted { "1" } else { "0" }];
        // Never louder than meant, not even for a moment.
        if to.muted {
            self.ctl(&mute);
            self.ctl(&volume);
        } else {
            self.ctl(&volume);
            self.ctl(&mute);
        }
    }

    /// What `wpctl` says; `None` when it fails or takes too long.
    fn ctl(&self, args: &[&str]) -> Option<String> {
        let mut child = Command::new(&self.tools.ctl)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let began = Instant::now();
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if began.elapsed() < TOOL_TAKES => {
                    thread::sleep(Duration::from_millis(5));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        let mut said = String::new();
        child
            .stdout
            .take()?
            .take(64 * 1024)
            .read_to_string(&mut said)
            .ok()?;
        ended.then_some(said)
    }
}

fn read_note(dir: &Path) -> Option<Note> {
    let text = fs::read(dir.join(NOTE)).ok()?;
    serde_json::from_slice(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_grows_for_thirty_seconds() {
        for (ms, loud) in [(0, 0.063), (15_000, 0.251), (30_000, 1.0), (600_000, 1.0)] {
            assert!((gain(ms) - loud).abs() < 0.001, "{ms}: {}", gain(ms));
        }
    }

    #[test]
    fn only_a_sound_nobody_hears_is_turned_up() {
        let level = |percent, muted| Level { percent, muted };
        let middle = Some(level(50, false));
        for (now, to) in [
            (level(40, true), middle),
            (level(100, true), middle),
            (level(34, false), middle),
            (level(0, false), middle),
            (level(35, false), None),
            (level(80, false), None),
        ] {
            assert_eq!(raised(now), to, "{now:?}");
        }
    }

    #[test]
    fn what_wpctl_says_is_understood() {
        let level = |percent, muted| Some(Level { percent, muted });
        assert_eq!(level_in("Volume: 0.40\n"), level(40, false));
        assert_eq!(level_in("Volume: 0.35 [MUTED]\n"), level(35, true));
        assert_eq!(level_in("Volume: 1.20\n"), level(120, false));
        for odd in [
            "",
            "0.40",
            "Volume:",
            "Volume: loud",
            "Volume: NaN",
            "Volume: -1",
        ] {
            assert_eq!(level_in(odd), None, "{odd:?}");
        }
        assert_eq!(
            number_in("id 57, type PipeWire:Interface:Node\n    alsa.card = \"0\"\n").as_deref(),
            Some("57")
        );
        for odd in [
            "",
            "id , type",
            "Object '@DEFAULT_AUDIO_SINK@' not found",
            "57",
        ] {
            assert_eq!(number_in(odd), None, "{odd:?}");
        }
    }

    #[test]
    fn the_chime_can_be_played_again_and_again() {
        let wav = include_bytes!("../data/chime.wav");
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        let u16_at = |i: usize| u16::from_le_bytes([wav[i], wav[i + 1]]);
        assert_eq!(u16_at(22), 1, "one channel");
        assert_eq!(u16_at(24), 24_000, "samples a second");
        assert_eq!(u16_at(34), 16, "bits");
        let samples: Vec<i16> = wav[44..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(samples.len(), 72_000, "three seconds");
        let peak = samples.iter().map(|s| s.unsigned_abs()).max();
        assert!(
            peak.is_some_and(|p| (20_000..=29_490).contains(&p)),
            "{peak:?}"
        );
        assert!(samples[..2].iter().all(|s| s.abs() < 10), "no click");
        assert!(samples[69_600..].iter().all(|s| *s == 0), "ends in silence");
    }
}
