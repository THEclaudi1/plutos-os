//! `pikko-session`: what the "Pikko (preview)" login-screen entry runs.
//!
//! Before starting labwc it merges the package's labwc config with the
//! user's overrides into `$XDG_RUNTIME_DIR/pikko/labwc` (see
//! `pikko_session::compose`) and starts labwc on that folder.
//!
//! Sets the session's environment (desktop names, toolkit hints, keyboard
//! layout from GNOME's setting, `PIKKO_WL_DIR`), then supervises labwc: it
//! starts labwc as a child (which dies with it, PR_SET_PDEATHSIG), forwards
//! SIGTERM, SIGHUP and SIGINT to it, and exits with labwc's status (128 +
//! signal when labwc was killed). After labwc ends it also stops
//! `pikko-session.target`, unsets the session environment and removes
//! trusted.env, in case pikko-session-start could not. It also keeps
//! `/run/pikko-greeter/started-<uid>` while the session runs and removes it
//! when labwc exits with status 0 (the greeter's crash notice).

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use pikko_session::env::{
    GREETER_RUN_DIR, IMPORTED_NAMES, LABWC_BIN, LABWC_CONFIG_DIR, SESSION_START, SESSION_TARGET,
    ensure_private_dir, fcitx5_installed, gnome_xkb_layout, gnome_xkb_options_text, greeter_marker,
    session_env_with, trusted_env_path, wl_dir,
};
use pikko_session::systemd::{AutostartDirs, session_manager};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

fn fail(msg: &str) -> ! {
    eprintln!("pikko-session: {msg}");
    std::process::exit(1);
}

/// labwc (by absolute path, never a PATH lookup: a `labwc` earlier on the
/// user's PATH never becomes the compositor), its config folder and its
/// startup command. Test builds may take them from the environment;
/// packaged builds never do.
fn launch_paths() -> (PathBuf, PathBuf, PathBuf) {
    #[allow(unused_mut)]
    let mut paths = (
        PathBuf::from(LABWC_BIN),
        PathBuf::from(LABWC_CONFIG_DIR),
        PathBuf::from(SESSION_START),
    );
    #[cfg(feature = "test-hooks")]
    {
        let get = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        if let Some(p) = get("PIKKO_SESSION_LABWC") {
            paths.0 = p;
        }
        if let Some(p) = get("PIKKO_SESSION_LABWC_CONFIG") {
            paths.1 = p;
        }
        if let Some(p) = get("PIKKO_SESSION_START") {
            paths.2 = p;
        }
    }
    paths
}

/// The folder of the greeter's crash markers. Test builds may name another.
fn marker_dir() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(d) = std::env::var_os("PIKKO_GREETER_RUN_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    PathBuf::from(GREETER_RUN_DIR)
}

/// Writes `started-<uid>` when the session starts. The folder must already
/// exist (the greeter package makes it); without it, or when someone else
/// holds the name, there is simply no marker. A leftover from a crash is
/// replaced, and a link planted in its place is never followed.
fn write_marker(path: &Path) {
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::remove_file(path);
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path);
}

/// After labwc: what pikko-session-start does on a clean stop, done again
/// in case it was killed. Each step is harmless when already done.
fn backstop(runtime: &Path) {
    let _ = std::fs::remove_file(trusted_env_path(runtime));
    let _ = std::fs::remove_file(pikko_session::env::apps_env_path(runtime));
    let dirs = AutostartDirs::from_env(|_| None);
    match session_manager(Vec::new(), dirs, runtime) {
        Ok(m) => {
            if let Err(e) = m.stop_target(SESSION_TARGET) {
                eprintln!("pikko-session: can't stop {SESSION_TARGET}: {e}");
            }
            let names: Vec<String> = IMPORTED_NAMES.iter().map(|n| n.to_string()).collect();
            if let Err(e) = m.unset_env(&names) {
                eprintln!("pikko-session: can't unset the session environment: {e}");
            }
        }
        Err(e) => eprintln!("pikko-session: no systemd user manager to clean up: {e}"),
    }
}

fn main() {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| fail("XDG_RUNTIME_DIR is not set"));
    let wl = wl_dir(&runtime);
    if let Err(e) = ensure_private_dir(&wl) {
        fail(&format!("can't prepare {}: {e}", wl.display()));
    }

    // A new sign-in starts in the first layout, whatever the picker left.
    let _ = pikko_session::compose::set_layout_first(&runtime, 0);
    let mut env = session_env_with(
        gnome_xkb_layout().as_ref(),
        gnome_xkb_options_text().as_deref(),
        fcitx5_installed(),
    );
    env.push(("PIKKO_WL_DIR".into(), wl.display().to_string()));

    // Registered before labwc starts, so no signal is lost in between.
    let mut signals = Signals::new([SIGTERM, SIGHUP, SIGINT])
        .unwrap_or_else(|e| fail(&format!("can't watch signals: {e}")));

    // SAFETY: getuid has no preconditions.
    let marker = greeter_marker(&marker_dir(), unsafe { libc::getuid() });
    write_marker(&marker);

    let (labwc, pkg_config, start) = launch_paths();
    // labwc reads its -C folder only at startup, so the package's files and
    // the user's choices are merged before it runs. A failure falls back to
    // the package folder (one log line).
    let config = pikko_session::compose::labwc_config_for_session(&pkg_config, &runtime);
    // SAFETY: getpid has no preconditions.
    let supervisor = unsafe { libc::getpid() };
    let mut cmd = Command::new(&labwc);
    cmd.arg("-C")
        .arg(&config)
        .arg("-s")
        .arg(&start)
        .envs(env.iter().map(|(k, v)| (k, v)))
        // A forced GTK theme would defeat the colour scheme.
        .env_remove("GTK_THEME");
    // SAFETY: the closure calls only prctl and getppid, both
    // async-signal-safe, and allocates nothing.
    unsafe {
        cmd.pre_exec(move || {
            // labwc gets SIGTERM if pikko-session dies (this main thread
            // forks it and lives as long as the process).
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM as libc::c_ulong) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // pikko-session died before the prctl took effect.
            if libc::getppid() != supervisor {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| fail(&format!("can't start {}: {e}", Path::new(&labwc).display())));
    let pid = child.id() as libc::pid_t;

    let labwc_done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done = labwc_done.clone();
    std::thread::spawn(move || {
        for sig in signals.forever() {
            if done.load(std::sync::atomic::Ordering::SeqCst) {
                continue; // labwc is reaped; its pid may belong to someone else now
            }
            // SAFETY: kill has no memory-safety preconditions. labwc is not
            // reaped before the main thread's wait returns, so the pid is
            // still labwc's.
            unsafe {
                libc::kill(pid, sig);
            }
        }
    });

    let status = child
        .wait()
        .unwrap_or_else(|e| fail(&format!("lost labwc: {e}")));
    labwc_done.store(true, std::sync::atomic::Ordering::SeqCst);
    // A clean end removes the marker; a crash leaves it for the greeter.
    if status.success() {
        let _ = std::fs::remove_file(&marker);
    }
    backstop(&runtime);
    let code = match status.code() {
        Some(c) => c,
        None => {
            use std::os::unix::process::ExitStatusExt;
            128 + status.signal().unwrap_or(0)
        }
    };
    std::process::exit(code);
}
