//! `pikko-drafts --scan`: at sign-in, tells the user once if Notes kept unsaved work from last
//! time. A tiny binary (no GTK). It only reads: it never applies or clears a draft (Notes'
//! start-up does that), never opens an app, and the notification carries counts only, never
//! any note text. With nothing to recover it exits silently.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pikko_apps_core::drafts::{pid_alive, scan_orphans};
use pikko_apps_core::notes::{NotesStore, pending_recoveries};
use zbus::Variant;

const TITLE: &str = "I kept your unsaved work";
const ACTION_KEY: &str = "open-notes";
const ACTION_LABEL: &str = "Open Notes";
const NOTES_DESKTOP_ID: &str = "org.pikkoos.Notes";

/// `$XDG_*` when absolute, else `$HOME/<fallback>`; then `pikko/<leaf>` (as Notes does).
fn dir(var: &str, home: &Path, fallback: &str, leaf: &str) -> PathBuf {
    let base = match std::env::var(var) {
        Ok(p) if Path::new(&p).is_absolute() => PathBuf::from(p),
        _ => home.join(fallback),
    };
    base.join("pikko").join(leaf)
}

fn body(n: usize) -> String {
    let noun = if n == 1 { "note" } else { "notes" };
    format!("{n} unsaved {noun} from last time. Open Notes to see them.")
}

fn count_pending(home: &Path) -> usize {
    let drafts = dir("XDG_STATE_HOME", home, ".local/state", "drafts");
    let orphans = scan_orphans(&drafts, &pid_alive);
    if orphans.is_empty() {
        return 0;
    }
    let notes = dir("XDG_DATA_HOME", home, ".local/share", "notes");
    match NotesStore::open(&notes) {
        Ok(store) => pending_recoveries(&store, orphans).len(),
        Err(_) => 0,
    }
}

fn notify(n: usize) -> zbus::Result<()> {
    zbus::block_on(notify_async(n))
}

async fn notify_async(n: usize) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let mut hints: HashMap<&str, Variant> = HashMap::new();
    hints.insert("desktop-entry", Variant::from(NOTES_DESKTOP_ID));
    let actions = vec![ACTION_KEY, ACTION_LABEL];
    conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &("Notes", 0u32, "", TITLE, body(n), actions, hints, -1i32),
    )
    .await?;
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--scan") || args.next().is_some() {
        eprintln!("usage: pikko-drafts --scan");
        return ExitCode::from(2);
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return ExitCode::SUCCESS;
    };
    let n = count_pending(&home);
    if n == 0 {
        return ExitCode::SUCCESS;
    }
    if let Err(e) = notify(n) {
        // The drafts stay where they are; Notes recovers them when opened.
        eprintln!("pikko-drafts: could not post the notification: {e}");
    }
    ExitCode::SUCCESS
}
