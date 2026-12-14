//! Sound for the control centre, through WirePlumber's `wpctl` and
//! PipeWire's `pw-dump`, each run from its fixed path with fixed arguments
//! (never through a shell; nothing the page sends becomes an argument
//! except a percentage the host formats itself and a node id the host
//! itself listed):
//! - `wpctl get-volume @DEFAULT_AUDIO_SINK@`,
//!   `wpctl set-volume @DEFAULT_AUDIO_SINK@ <n>% -l 1.0` and
//!   `wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle` (the mute key);
//! - `pw-dump` for the outputs (`media.class == "Audio/Sink"`);
//! - `wpctl set-default <id>`, only for an id in the latest list.
//!
//! Test hooks only: `PIKKO_TEST_AUDIO_BIN` names a folder holding stand-in
//! `wpctl` and `pw-dump` programs (the rig has no PipeWire).

use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::Duration;

use gtk4::{gio, glib};
use pikko_bridge::SoundOutput;
use pikko_shell_core::control::{
    PW_DUMP_ARGS, WPCTL_GET_VOLUME, WPCTL_TOGGLE_MUTE, parse_muted, parse_sinks, parse_volume,
    set_default_args, set_volume_args,
};

pub const NOT_SET: &str = "Plutos couldn't change the sound. Try again.";
pub const NOT_LISTED: &str = "That sound output isn't there any more.";

/// How long a sound tool may take before it is stopped.
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);

/// The largest output read from a tool (pw-dump of a busy graph is big).
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

fn program(name: &str) -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(dir) = std::env::var_os("PIKKO_TEST_AUDIO_BIN").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join(name);
    }
    PathBuf::from("/usr/bin").join(name)
}

/// Runs `name` (`wpctl` or `pw-dump`) with `args`, no shell, no stdin;
/// its standard output when it exits 0 within the time allowed.
async fn run(name: &str, args: &[&str]) -> Option<String> {
    let path = program(name);
    let mut argv: Vec<&OsStr> = vec![path.as_os_str()];
    argv.extend(args.iter().map(OsStr::new));
    let proc = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .map_err(|e| eprintln!("pikko-shell: {name} didn't start: {e}"))
    .ok()?;
    let done = glib::future_with_timeout(TOOL_TIMEOUT, proc.communicate_utf8_future(None)).await;
    let (out, _) = match done {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            eprintln!("pikko-shell: {name} failed: {e}");
            return None;
        }
        Err(_) => {
            eprintln!("pikko-shell: {name} took too long and was stopped");
            proc.force_exit();
            return None;
        }
    };
    if !proc.is_successful() {
        return None;
    }
    let out = out.map(|s| s.to_string()).unwrap_or_default();
    (out.len() <= MAX_OUTPUT).then_some(out)
}

/// `pw-dump`'s JSON (the whole graph), for the privacy dots; `None` when it
/// could not be read.
pub async fn graph_json() -> Option<String> {
    run("pw-dump", &PW_DUMP_ARGS).await
}

/// The volume of the output in use, 0 to 100; `None` without sound.
pub async fn volume() -> Option<u8> {
    level().await.map(|(v, _)| v)
}

/// The volume of the output in use, 0 to 100, and whether it is muted;
/// `None` without sound.
pub async fn level() -> Option<(u8, bool)> {
    let out = run("wpctl", &WPCTL_GET_VOLUME).await?;
    Some((parse_volume(&out)?, parse_muted(&out)))
}

/// Mutes the output in use, or unmutes it.
pub async fn toggle_mute() -> Result<(), &'static str> {
    run("wpctl", &WPCTL_TOGGLE_MUTE)
        .await
        .map(|_| ())
        .ok_or(NOT_SET)
}

/// The sound outputs, the one in use marked.
pub async fn outputs() -> Vec<SoundOutput> {
    match run("pw-dump", &PW_DUMP_ARGS).await {
        Some(json) => parse_sinks(&json),
        None => Vec::new(),
    }
}

/// Sets the volume of the output in use (at most 100%).
pub async fn set_volume(percent: u8) -> Result<(), &'static str> {
    let args = set_volume_args(percent);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run("wpctl", &args).await.map(|_| ()).ok_or(NOT_SET)
}

/// Makes `node` the output in use, if it is one of `listed`.
pub async fn set_output(node: u32, listed: &[SoundOutput]) -> Result<(), &'static str> {
    let args = set_default_args(node, listed).ok_or(NOT_LISTED)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run("wpctl", &args).await.map(|_| ()).ok_or(NOT_SET)
}
