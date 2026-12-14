//! Screen recording (design 9.2.13): `wf-recorder` run on the shell's own
//! (trusted) Wayland socket, no audio in v1.
//!
//! - The argv is fixed: `wf-recorder -o <output> -f <dir>/Recording from
//!   <YYYY-MM-DD HH-MM-SS>.mp4`. The output must be a plain connector name
//!   (the host also checks it is a current head); the file name is the
//!   recorder's own, never taken from outside.
//! - One recording at a time: a second [`Recorder::start`] is refused.
//! - [`Recorder::stop`] sends SIGINT and waits, so the file is finalised
//!   (wf-recorder writes the mp4's index on SIGINT). The child also gets
//!   SIGINT when the shell dies (parent-death signal), so it never records
//!   on after the shell is gone, and when the [`Recorder`] is dropped.
//! - Nothing leaves the device: the file is written to the user's Videos
//!   folder only. The folder is made when missing (a symlinked `Videos` is
//!   followed, as people move it to another disk); the file is created new
//!   (`O_EXCL`, never through a symlink) before the recorder opens it, and
//!   a taken name gets " (2)", " (3)", ….
//! - The host stops a recording on lock, when its screen goes, and after
//!   [`MAX_LENGTH`].

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
use pikko_shell_core::notify::Incoming;
use rustix::process::{Pid, Signal, kill_process};

/// The program, found on `PATH`.
pub const PROGRAM: &str = "wf-recorder";
/// A recording ends by itself after this long.
pub const MAX_LENGTH: Duration = Duration::from_secs(2 * 60 * 60);
/// How long a stop waits for the file to be finalised.
const STOP_WAIT: Duration = Duration::from_secs(15);
/// The longest output name taken.
const MAX_OUTPUT_LEN: usize = 64;
/// Names tried for one second's recordings.
const MAX_SAME_NAME: u32 = 99;

/// Why there is no recording.
#[derive(Debug)]
pub enum RecError {
    /// A recording is already running.
    Busy,
    /// The output name is not a plain connector name.
    BadOutput,
    /// `wf-recorder` isn't installed.
    NoRecorder,
    /// The folder or file couldn't be made.
    Folder(io::Error),
    /// The recorder couldn't be started, or stopped at once.
    Spawn(io::Error),
}

impl fmt::Display for RecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecError::Busy => write!(f, "a recording is already running"),
            RecError::BadOutput => write!(f, "not a screen name"),
            RecError::NoRecorder => write!(f, "wf-recorder isn't installed"),
            RecError::Folder(e) => write!(f, "the recording's file couldn't be made: {e}"),
            RecError::Spawn(e) => write!(f, "the recorder didn't start: {e}"),
        }
    }
}

/// How a recording ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Finished {
    /// The file is there and has something in it.
    Saved(PathBuf),
    /// Nothing was recorded (the file was empty and is removed).
    Empty,
}

/// `Recording from 2026-12-02 09-05-07.mp4` (`n` = 1), or with ` (n)`.
pub fn file_name(at: NaiveDateTime, n: u32) -> String {
    let stamp = at.format("%Y-%m-%d %H-%M-%S");
    if n <= 1 {
        format!("Recording from {stamp}.mp4")
    } else {
        format!("Recording from {stamp} ({n}).mp4")
    }
}

/// The fixed argv after the program: `-o <output> -f <file>`.
pub fn argv(output: &str, file: &Path) -> Vec<std::ffi::OsString> {
    vec![
        "-o".into(),
        output.into(),
        "-f".into(),
        file.as_os_str().to_owned(),
    ]
}

/// Whether `output` is a plain connector name (`eDP-1`, `HEADLESS-1`,
/// `DP-2`): letters, digits, `-`, `_` and `.`, never starting with `-` (so
/// it can't be read as an option).
pub fn valid_output(output: &str) -> bool {
    !output.is_empty()
        && output.len() <= MAX_OUTPUT_LEN
        && !output.starts_with('-')
        && output
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// A recording that is running.
pub struct Running {
    child: Child,
    path: PathBuf,
    output: String,
    started: Instant,
}

impl Running {
    /// The screen it records.
    pub fn output(&self) -> &str {
        &self.output
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Whether the recorder has ended by itself (its screen went, or it
    /// failed), and how. Does not block.
    pub fn exited(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// SIGINT, then waits for the file to be finalised (up to
    /// [`STOP_WAIT`]; then the recorder is killed, which may leave the file
    /// unplayable, and that is said). Blocks: run it off the main loop.
    pub fn stop(mut self) -> Result<Finished, RecError> {
        if self.child.try_wait().ok().flatten().is_none() {
            if let Some(pid) = Pid::from_raw(self.child.id() as i32) {
                let _ = kill_process(pid, Signal::INT);
            }
            let deadline = Instant::now() + STOP_WAIT;
            loop {
                match self.child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Ok(None) => {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        return Err(RecError::Spawn(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "the recorder didn't finish",
                        )));
                    }
                    Err(e) => return Err(RecError::Spawn(e)),
                }
            }
        }
        Ok(finish(&self.path))
    }
}

impl Drop for Running {
    /// Dropped while running (the shell is going): the file is finalised
    /// as far as a moment allows; the recorder is never left running.
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        if let Some(pid) = Pid::from_raw(self.child.id() as i32) {
            let _ = kill_process(pid, Signal::INT);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the file is now: kept when it has something, removed when empty.
fn finish(path: &Path) -> Finished {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && m.len() > 0 => Finished::Saved(path.to_owned()),
        Ok(m) if m.is_file() => {
            let _ = fs::remove_file(path);
            Finished::Empty
        }
        _ => Finished::Empty,
    }
}

/// The one recording the shell may have.
#[derive(Default)]
pub struct Recorder {
    running: Option<Running>,
}

impl Recorder {
    pub fn is_recording(&self) -> bool {
        self.running.is_some()
    }

    /// The screen being recorded.
    pub fn output(&self) -> Option<&str> {
        self.running.as_ref().map(Running::output)
    }

    /// Starts recording `output` into `dir`. Must be called on the main
    /// thread (the parent-death signal follows the thread that started the
    /// child). The host has checked `output` is a current head.
    pub fn start(&mut self, output: &str, dir: &Path) -> Result<(), RecError> {
        self.start_at(output, dir, chrono::Local::now().naive_local())
    }

    fn start_at(&mut self, output: &str, dir: &Path, at: NaiveDateTime) -> Result<(), RecError> {
        if self.running.is_some() {
            return Err(RecError::Busy);
        }
        if !valid_output(output) {
            return Err(RecError::BadOutput);
        }
        make_dir(dir).map_err(RecError::Folder)?;
        let path = create_file(dir, at).map_err(RecError::Folder)?;
        let mut cmd = Command::new(PROGRAM);
        cmd.args(argv(output, &path))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        // SAFETY: only an async-signal-safe prctl between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                rustix::process::set_parent_process_death_signal(Some(Signal::INT))
                    .map_err(io::Error::from)
            });
        }
        match cmd.spawn() {
            Ok(child) => {
                self.running = Some(Running {
                    child,
                    path,
                    output: output.to_owned(),
                    started: Instant::now(),
                });
                Ok(())
            }
            Err(e) => {
                let _ = fs::remove_file(&path);
                Err(if e.kind() == io::ErrorKind::NotFound {
                    RecError::NoRecorder
                } else {
                    RecError::Spawn(e)
                })
            }
        }
    }

    /// Hands the running recording over (to stop it off the main loop).
    pub fn take(&mut self) -> Option<Running> {
        self.running.take()
    }

    /// Whether the recording has ended by itself; if so it is handed over
    /// (already finished) to be reported.
    pub fn reap(&mut self) -> Option<Running> {
        if self.running.as_mut()?.exited().is_some() {
            return self.running.take();
        }
        None
    }

    /// Whether the running recording has reached [`MAX_LENGTH`].
    pub fn too_long(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|r| r.elapsed() >= MAX_LENGTH)
    }
}

/// `dir`, made when missing (a symlink to a folder is followed).
fn make_dir(dir: &Path) -> io::Result<()> {
    match fs::metadata(dir) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(io::ErrorKind::NotADirectory.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(dir) {
            // A dangling symlink: not ours to replace.
            Ok(_) => Err(e),
            Err(_) => fs::create_dir_all(dir),
        },
        Err(e) => Err(e),
    }
}

/// The new, empty file for a recording started `at`: never an existing one
/// and never through a symlink.
fn create_file(dir: &Path, at: NaiveDateTime) -> io::Result<PathBuf> {
    for n in 1..=MAX_SAME_NAME {
        let path = dir.join(file_name(at, n));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o644)
            .open(&path)
        {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Who the recording notifications are from.
pub const FROM: &str = "Screen recording";
/// The notification for a saved recording: fixed words, the file name as
/// its body, and one action that opens the file.
pub const SAVED: &str = "Recording saved";
pub const OPEN_ACTION: &str = "open";
pub const OPEN_LABEL: &str = "Open";
/// The notification when a recording ended without a file.
pub const NOT_SAVED: &str = "Recording not saved";

fn note(summary: &str, body: &str, open: bool) -> Incoming {
    Incoming {
        app_name: FROM.to_owned(),
        summary: summary.to_owned(),
        body: body.to_owned(),
        actions: if open {
            vec![(OPEN_ACTION.to_owned(), OPEN_LABEL.to_owned())]
        } else {
            Vec::new()
        },
        expire_timeout: -1,
        replaces_id: 0,
        desktop_entry: None,
        critical: false,
    }
}

/// "Recording saved", the file's name, and Open.
pub fn saved_notification(file_name: &str) -> Incoming {
    note(SAVED, file_name, true)
}

/// A plain notification (no action): why a recording ended, or didn't
/// happen.
pub fn plain_notification(summary: &str, body: &str) -> Incoming {
    note(summary, body, false)
}
