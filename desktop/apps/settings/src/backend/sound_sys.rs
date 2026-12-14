//! The production [`SoundPort`]: `wpctl`, `pw-dump`, `pw-record` and `pw-play`
//! from `/usr/bin`, started with `gio::Subprocess` from an argument list (never
//! a shell), with no input, their errors dropped, and a time limit on each.
//!
//! Test hooks only: `PIKKO_TEST_AUDIO_BIN` names a folder holding stand-ins
//! for these programs (the rig has no PipeWire).

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use gio::glib;
use gio::prelude::*;

use super::sound::{MicStream, SoundPort, pcm_of};

/// How long a tool may take before it is stopped (`pw-play` of an alert too).
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);
/// The largest output read from a tool (pw-dump of a busy graph is big).
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// The most samples held between two looks (one second at 8 kHz).
const MAX_PENDING: usize = 8000;

const FAILED: &str = "I couldn't change the sound. Try again.";
const NO_MIC: &str = "I couldn't start the microphone.";

fn program(name: &str) -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(dir) = std::env::var_os("PIKKO_TEST_AUDIO_BIN").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join(name);
    }
    PathBuf::from("/usr/bin").join(name)
}

fn blame(name: &str, e: impl std::fmt::Display) {
    // For whoever debugs it; never shown, never the tool's output.
    glib::g_debug!("pikko-settings", "{name}: {e}");
}

/// Runs `name` with `args`; its standard output when it exits 0 in time.
async fn run(name: &str, args: &[&str]) -> Result<String, String> {
    let path = program(name);
    let mut argv: Vec<&OsStr> = vec![path.as_os_str()];
    argv.extend(args.iter().map(OsStr::new));
    let proc = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .map_err(|e| {
        blame(name, e);
        FAILED.to_owned()
    })?;
    let done = glib::future_with_timeout(TOOL_TIMEOUT, proc.communicate_utf8_future(None)).await;
    let out = match done {
        Ok(Ok((out, _))) => out,
        Ok(Err(e)) => {
            blame(name, e);
            return Err(FAILED.to_owned());
        }
        Err(_) => {
            blame(name, "took too long");
            proc.force_exit();
            return Err(FAILED.to_owned());
        }
    };
    if !proc.is_successful() {
        return Err(FAILED.to_owned());
    }
    let out = out.map(|s| s.to_string()).unwrap_or_default();
    if out.len() > MAX_OUTPUT {
        return Err(FAILED.to_owned());
    }
    Ok(out)
}

pub struct PipeWire;

impl PipeWire {
    pub fn new() -> PipeWire {
        PipeWire
    }
}

impl Default for PipeWire {
    fn default() -> Self {
        Self::new()
    }
}

/// A running `pw-record`: what it has sent and not yet been read.
struct Recording {
    proc: gio::Subprocess,
    pcm: Rc<RefCell<Vec<i16>>>,
    ended: Rc<Cell<bool>>,
}

impl MicStream for Recording {
    fn drain(&self) -> Vec<i16> {
        std::mem::take(&mut *self.pcm.borrow_mut())
    }

    fn ended(&self) -> bool {
        self.ended.get()
    }

    fn stop(&self) {
        self.proc.force_exit();
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.proc.force_exit();
    }
}

#[async_trait(?Send)]
impl SoundPort for PipeWire {
    async fn pw_dump(&self) -> Result<String, String> {
        run("pw-dump", &[]).await
    }

    async fn wpctl(&self, args: &[String]) -> Result<String, String> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        run("wpctl", &args).await
    }

    async fn play(&self, file: &str) -> Result<(), String> {
        run("pw-play", &[file]).await.map(|_| ())
    }

    fn mic_start(&self, node: u32) -> Result<Rc<dyn MicStream>, String> {
        let path = program("pw-record");
        let node = node.to_string();
        let args = [
            "--raw",
            "--rate",
            "8000",
            "--channels",
            "1",
            "--format",
            "s16",
            "--target",
            &node,
            "-",
        ];
        let mut argv: Vec<&OsStr> = vec![path.as_os_str()];
        argv.extend(args.iter().map(OsStr::new));
        let proc = gio::Subprocess::newv(
            &argv,
            gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
        )
        .map_err(|e| {
            blame("pw-record", e);
            NO_MIC.to_owned()
        })?;
        let Some(stream) = proc.stdout_pipe() else {
            proc.force_exit();
            return Err(NO_MIC.into());
        };
        let pcm: Rc<RefCell<Vec<i16>>> = Rc::new(RefCell::new(Vec::new()));
        let ended = Rc::new(Cell::new(false));
        {
            let pcm = pcm.clone();
            let ended = ended.clone();
            glib::spawn_future_local(async move {
                let mut odd: Option<u8> = None;
                loop {
                    match stream
                        .read_bytes_future(4096, glib::Priority::DEFAULT)
                        .await
                    {
                        Ok(bytes) if !bytes.is_empty() => {
                            let mut data = Vec::with_capacity(bytes.len() + 1);
                            data.extend(odd.take());
                            data.extend_from_slice(&bytes);
                            if data.len() % 2 == 1 {
                                odd = data.pop();
                            }
                            let mut held = pcm.borrow_mut();
                            if held.len() < MAX_PENDING {
                                held.extend(pcm_of(&data));
                            }
                        }
                        _ => break,
                    }
                }
                ended.set(true);
            });
        }
        Ok(Rc::new(Recording { proc, pcm, ended }))
    }
}
