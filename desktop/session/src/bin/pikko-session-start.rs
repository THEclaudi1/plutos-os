//! `pikko-session-start`: labwc's startup command (`labwc -s`).
//!
//! 1. Registers the apps' restricted socket `$XDG_RUNTIME_DIR/wayland-<N>`
//!    with security-context-v1 on the real display (`WAYLAND_DISPLAY`, a name
//!    or an absolute path) and holds it open.
//! 2. Writes `$XDG_RUNTIME_DIR/pikko/trusted.env` (`WAYLAND_DISPLAY=<real
//!    display as labwc gave it>`), read only by trusted units.
//! 3. Imports `WAYLAND_DISPLAY=wayland-<N>` and the other harmless session
//!    variables (`env::IMPORTED_NAMES`) into systemd and D-Bus activation,
//!    then starts `pikko-session.target`, then the autostart entries, each in
//!    a transient scope.
//! 4. On SIGTERM/SIGINT/SIGHUP, or when labwc goes away, stops the target,
//!    unsets what it imported, and removes trusted.env and the apps' socket.
//!
//! It fails closed on what keeps apps off the real display: without the
//! apps' socket, the systemd user manager or a working import, it starts
//! nothing, removes trusted.env, asks labwc to quit so the session ends
//! visibly, and exits 1.
//!
//! Starting `pikko-session.target` failing is different, on purpose: that
//! only means no shell (or no polkit agent). The apps' socket and the
//! import are already in place, so nothing reaches the real display, and
//! labwc's root menu (a click on the desktop) still offers Terminal and
//! Log out, neither of which needs the shell (rulings P13, P31). Ending the
//! session there would throw away a usable, safe session, so it logs and
//! carries on: the autostart entries still start, and the user can log out.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use pikko_session::env::{
    SESSION_TARGET, apps_env_path, ensure_private_dir, imported_env, pikko_dir, real_display_path,
    trusted_env_contents, trusted_env_path, write_private_file,
};
use pikko_session::seccontext;
use pikko_session::systemd::{AutostartDirs, session_manager};
use pikko_shell_core::autostart::{SYSTEM_ALLOW, select};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

fn log(msg: &str) {
    eprintln!("pikko-session-start: {msg}");
}

fn var(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

/// Ends the session: removes trusted.env, asks labwc to quit and exits 1.
/// labwc double-forks its startup command, so it is not our parent; it is
/// found through `LABWC_PID` (which labwc sets for its children) and
/// signalled only if that process is this user's and is named `labwc`, so a
/// test run outside a session never signals anything else.
fn end_session(msg: &str, trusted: Option<&Path>) -> ! {
    log(&format!("{msg}; ending the session"));
    if let Some(t) = trusted {
        let _ = std::fs::remove_file(t);
        let _ = std::fs::remove_file(t.with_file_name("apps.env"));
    }
    if let Some(pid) = labwc_pid() {
        // SAFETY: kill has no memory-safety preconditions.
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
    std::process::exit(1);
}

fn labwc_pid() -> Option<libc::pid_t> {
    use std::os::unix::fs::MetadataExt;
    let pid = var("LABWC_PID")?
        .parse::<libc::pid_t>()
        .ok()
        .filter(|p| *p > 1)?;
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let owner = std::fs::metadata(format!("/proc/{pid}")).ok()?.uid();
    // SAFETY: getuid has no preconditions and cannot fail.
    (comm.trim_end() == "labwc" && owner == unsafe { libc::getuid() }).then_some(pid)
}

enum End {
    Signal(i32),
    CompositorGone(std::io::Error),
}

fn main() {
    // Watch signals first, so a stop during start-up still cleans up.
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])
        .unwrap_or_else(|e| end_session(&format!("can't watch signals: {e}"), None));

    let runtime = var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| end_session("XDG_RUNTIME_DIR is not set", None));
    let display = var("WAYLAND_DISPLAY").unwrap_or_default();
    let real = real_display_path(&display, &runtime)
        .unwrap_or_else(|| end_session("WAYLAND_DISPLAY is not set", None));
    let trusted = trusted_env_contents(&display).unwrap_or_else(|| {
        end_session(
            "WAYLAND_DISPLAY has characters a unit's EnvironmentFile can't hold",
            None,
        )
    });

    let dir = pikko_dir(&runtime);
    if let Err(e) = ensure_private_dir(&dir) {
        end_session(&format!("can't prepare {}: {e}", dir.display()), None);
    }

    // No restricted socket means no session: apps never get the real one.
    let (apps, link) = seccontext::create(&real, &runtime)
        .unwrap_or_else(|e| end_session(&format!("can't make the apps' socket: {e}"), None));

    let trusted_path = trusted_env_path(&runtime);
    if let Err(e) = write_private_file(&trusted_path, &trusted) {
        end_session(
            &format!("can't write {}: {e}", trusted_path.display()),
            Some(&trusted_path),
        );
    }

    let apps_path = apps_env_path(&runtime);
    if let Err(e) = write_private_file(&apps_path, &format!("WAYLAND_DISPLAY={}\n", apps.name())) {
        end_session(
            &format!("can't write {}: {e}", apps_path.display()),
            Some(&trusted_path),
        );
    }

    // Apps follow the dark look, unless the user chose a scheme themselves.
    match pikko_session::env::set_default_dark_scheme() {
        Ok(true) => log("colour scheme set to prefer-dark"),
        Ok(false) => {}
        Err(e) => log(&format!("can't set the colour scheme: {e}")),
    }

    let imported = imported_env(apps.name(), var);
    let dirs = AutostartDirs::from_env(var);
    let mgr = session_manager(imported.clone(), dirs.clone(), &runtime).unwrap_or_else(|e| {
        end_session(
            &format!("no systemd user manager: {e}"),
            Some(&trusted_path),
        )
    });

    // XDG_SESSION_ID (and the apps' socket) must be in the manager before
    // the target starts; without them nothing starts. One retry.
    if let Err(first) = mgr.import_env(&imported) {
        log(&format!(
            "environment import failed ({first}), trying again"
        ));
        if let Err(e) = mgr.import_env(&imported) {
            end_session(
                &format!("environment import failed: {e}"),
                Some(&trusted_path),
            );
        }
    }
    // Survivable, not fatal (see the top): the session stays, with labwc's
    // root menu (Terminal, Log out) and no shell.
    if let Err(e) = mgr.start_target(SESSION_TARGET) {
        log(&format!(
            "can't start {SESSION_TARGET}: {e}; the session carries on without it \
             (labwc's root menu still has Terminal and Log out)"
        ));
    }
    let current = var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let desktops: Vec<&str> = current.split(':').filter(|d| !d.is_empty()).collect();
    for id in select(
        &dirs.user_entries(&desktops),
        &dirs.system_entries(&desktops),
        SYSTEM_ALLOW,
    ) {
        if let Err(e) = mgr.launch_scope(&id) {
            log(&format!("autostart {id}: {e}"));
        }
    }

    let (tx, rx) = mpsc::channel();
    let sig_tx = tx.clone();
    std::thread::spawn(move || {
        if let Some(sig) = signals.forever().next() {
            let _ = sig_tx.send(End::Signal(sig));
        }
    });
    std::thread::spawn(move || {
        let _ = tx.send(End::CompositorGone(link.run()));
    });

    match rx.recv() {
        Ok(End::Signal(sig)) => log(&format!("stopping (signal {sig})")),
        Ok(End::CompositorGone(e)) => log(&format!("stopping: {e}")),
        Err(_) => log("stopping"),
    }

    if let Err(e) = mgr.stop_target(SESSION_TARGET) {
        log(&format!("can't stop {SESSION_TARGET}: {e}"));
    }
    let names: Vec<String> = imported.iter().map(|(k, _)| k.clone()).collect();
    if let Err(e) = mgr.unset_env(&names) {
        log(&format!("can't unset the session environment: {e}"));
    }
    let _ = std::fs::remove_file(&trusted_path);
    let _ = std::fs::remove_file(&apps_path);
    drop(apps);
}
