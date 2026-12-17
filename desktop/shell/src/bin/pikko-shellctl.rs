//! pikko-shellctl: asks the running shell to do one thing, by name. Each
//! verb is exactly one `org.pikkoos.Shell1` call with fixed arguments;
//! there are no other arguments. labwc's key bindings run it (`Super` →
//! `focus-ask-bar`, `Super+C` → `toggle-control-centre`, `Super+N` →
//! `toggle-notifications`, the volume keys → `volume-up`, `volume-down`,
//! `mute-toggle`, the brightness keys → `brightness-up`, `brightness-down`,
//! which step by 5%, `Super+Space` → `toggle-command-bar`, `Super+M` →
//! `focus-menu-bar`, `Super+D` → `focus-dock`, `Super+Shift+D` →
//! `focus-desktop`, `Super+P` → `focus-card`, `Super+Tab` → `toggle-overview`, `Super+E` → `open-home`,
//! `Print` → `screenshot`, `Shift+Print` → `screenshot-bar`, `Super+L` → `lock`, `Ctrl+,` →
//! `open-settings`, `Ctrl+Alt+Esc` → `force-quit`; `close-top-surface` is not
//! bound: Esc is each surface's own). labwc's root menu runs `log-out`: the
//! shell's Log out ("Log out now?", then apps asked to close), never
//! labwc's own Exit.
//!
//! Two verbs work with the shell dead, as the safe desktop's fallbacks in
//! labwc's root menu (design 9.5.6):
//! - `open-terminal` (also Ctrl+Alt+T; ruling P13) is never a `Shell1`
//!   call: it starts the first installed terminal of a fixed list by
//!   desktop id (as a systemd unit of its own) with `WAYLAND_DISPLAY` set to
//!   the apps' socket from `pikko/apps.env`; the real socket labwc's child
//!   inherited never reaches the terminal (`terminal.rs`, shared with
//!   pikko-safe).
//! - `log-out` (ruling P31) asks the shell while the shell's bus name has
//!   an owner; when it has none, there is nothing to ask with, so it calls
//!   logind's `TerminateSession($XDG_SESSION_ID)` itself.
//! - `focus-ask-bar` (Super) with the shell down gives the safe card
//!   (pikko-safe, `org.pikkoos.Safe`) the keyboard, by activating it.
//!
//! Exit codes: 0 done, 1 the shell didn't answer / no terminal started /
//! not logged out, 2 not a verb (clap).

use clap::Parser;
use clap::builder::PossibleValuesParser;
use pikko_shell_core::safe::{
    FocusRoute, LogOutRoute, SAFE_BUS_NAME, SAFE_PATH, focus_route, log_out_route, valid_session_id,
};
use pikko_shell_core::shellctl::{BUS_NAME, INTERFACE, OPEN_TERMINAL, PATH, Verb};

#[path = "../app_unit.rs"]
mod app_unit;
#[path = "../terminal.rs"]
mod terminal;

#[derive(Parser)]
#[command(name = "pikko-shellctl", about = "Ask Pikko's shell to do one thing")]
struct Args {
    /// What to do.
    #[arg(value_parser = PossibleValuesParser::new(
        Verb::ALL.iter().map(|v| v.name()).chain([OPEN_TERMINAL])
    ))]
    verb: String,
}

fn fail(msg: &str) -> std::process::ExitCode {
    eprintln!("pikko-shellctl: {msg}");
    std::process::ExitCode::from(1)
}

fn open_terminal() -> std::process::ExitCode {
    // labwc's child, not inside a unit that may stop: GIO may start the
    // terminal itself if systemd won't.
    match zbus::block_on(terminal::open_terminal(true)) {
        Ok(_) => std::process::ExitCode::SUCCESS,
        Err(why) => fail(&why),
    }
}

/// Whether `name` has an owner on the session bus.
async fn owned(conn: &zbus::Connection, name: &str) -> zbus::Result<bool> {
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(name,),
    )
    .await?
    .body()
    .deserialize()
}

/// Super (`focus-ask-bar`): the shell's ask bar; with the shell down, the
/// safe card takes the keyboard (GApplication's `Activate`).
fn focus_ask_bar() -> std::process::ExitCode {
    let result = zbus::block_on(async {
        let conn = zbus::Connection::session().await?;
        let route = focus_route(
            owned(&conn, BUS_NAME).await?,
            owned(&conn, SAFE_BUS_NAME).await?,
        );
        match route {
            FocusRoute::Shell => {
                conn.call_method(
                    Some(BUS_NAME),
                    PATH,
                    Some(INTERFACE),
                    Verb::FocusAskBar.call().method(),
                    &(),
                )
                .await?;
            }
            FocusRoute::SafeCard => {
                let platform_data: std::collections::HashMap<&str, zbus::Variant> =
                    std::collections::HashMap::new();
                conn.call_method(
                    Some(SAFE_BUS_NAME),
                    SAFE_PATH,
                    Some("org.freedesktop.Application"),
                    "Activate",
                    &(platform_data,),
                )
                .await?;
            }
            FocusRoute::Nothing => return Ok(false),
        }
        Ok::<_, zbus::Error>(true)
    });
    match result {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => fail("Plutos's shell isn't running"),
        Err(e) => fail(&format!("Plutos's shell didn't answer: {e}")),
    }
}

/// labwc's root-menu Log out (ruling P31). The shell running: its own Log
/// out, which asks first. No shell: nothing can ask, so logind ends this
/// session at once (design 9.5.6: the root menu always offers Log out).
fn log_out() -> std::process::ExitCode {
    match zbus::block_on(log_out_now()) {
        Ok(None) => std::process::ExitCode::SUCCESS,
        Ok(Some(why)) => fail(why),
        Err(e) => fail(&format!("couldn't log out: {e}")),
    }
}

/// `Ok(Some(why))`: nothing was asked or ended, for that reason.
async fn log_out_now() -> zbus::Result<Option<&'static str>> {
    let conn = zbus::Connection::session().await?;
    match log_out_route(owned(&conn, BUS_NAME).await?) {
        LogOutRoute::Shell => {
            conn.call_method(
                Some(BUS_NAME),
                PATH,
                Some(INTERFACE),
                Verb::LogOut.call().method(),
                &(),
            )
            .await?;
        }
        LogOutRoute::Logind => {
            let raw = std::env::var("XDG_SESSION_ID").ok();
            let Some(id) = valid_session_id(raw.as_deref()) else {
                return Ok(Some("can't tell which session to end (XDG_SESSION_ID)"));
            };
            zbus::Connection::system()
                .await?
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    Some("org.freedesktop.login1.Manager"),
                    "TerminateSession",
                    &(id,),
                )
                .await?;
        }
    }
    Ok(None)
}

fn main() -> std::process::ExitCode {
    let args = Args::parse();
    if args.verb == OPEN_TERMINAL {
        return open_terminal();
    }
    let Some(verb) = Verb::from_name(&args.verb) else {
        return std::process::ExitCode::from(2);
    };
    if verb == Verb::LogOut {
        return log_out();
    }
    if verb == Verb::FocusAskBar {
        return focus_ask_bar();
    }
    let result = zbus::block_on(async {
        let conn = zbus::Connection::session().await?;
        let call = verb.call();
        match call.step() {
            Some(step) => {
                conn.call_method(
                    Some(BUS_NAME),
                    PATH,
                    Some(INTERFACE),
                    call.method(),
                    &(step,),
                )
                .await
            }
            None => {
                conn.call_method(Some(BUS_NAME), PATH, Some(INTERFACE), call.method(), &())
                    .await
            }
        }
        .map(|_| ())
    });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => fail(&format!("Plutos's shell didn't answer: {e}")),
    }
}
