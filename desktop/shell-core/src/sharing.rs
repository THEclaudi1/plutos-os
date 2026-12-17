//! Screen sharing (design 9.2.14): what the share picker shows and reads,
//! and when the menu bar's sharing dot is on.
//!
//! `xdg-desktop-portal-wlr` runs `chooser_cmd` (`chooser_type=dmenu`) and
//! writes the choices to its stdin, one per line: `Monitor: <output name>`
//! (and `Window: ...` lines when the compositor offers window capture, which
//! labwc does not). It reads the chosen line back from stdout; an empty
//! stdout or a non-zero exit means the user said no. The picker therefore
//! offers monitors only and prints the chosen line exactly as it was read.
//!
//! The "is something shared" check is the one SP2 uses for computer control
//! (`cc::share_probe`); both call [`probe`] so there is a single
//! implementation.

use std::time::Duration;

/// The portal's chooser program, as `chooser_cmd` names it.
pub const CHOOSER_CMD: &str = "/usr/libexec/pikko/pikko-share-picker";
/// The card's words.
pub const CARD_TITLE: &str = "An app wants to see your screen";
pub const CANCEL: &str = "Cancel";
/// Layer-shell namespace and AT-SPI name of the picker.
pub const NAMESPACE: &str = "pikko-share-picker";
/// The picker gives up (as Cancel) after this long.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// A monitor line starts with this.
pub const MONITOR_PREFIX: &str = "Monitor: ";
/// More lines than this are not read; no real desk has this many screens.
pub const MAX_MONITORS: usize = 16;
/// The most the picker reads from stdin.
pub const MAX_INPUT: usize = 64 * 1024;
/// The menu bar dot's reason while another program is sharing the screen.
pub const DOT_REASON: &str = "Shared";

/// One screen the portal offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    /// The line exactly as the portal wrote it (without the newline); this
    /// is what is printed back when the screen is chosen.
    pub line: String,
    /// The output name (for example `DP-1`), plain text for the button.
    pub name: String,
}

/// The monitors in what the portal wrote. Anything that is not a
/// `Monitor: <name>` line (windows, blanks, junk) is ignored.
pub fn parse_monitors(input: &str) -> Vec<Monitor> {
    input
        .lines()
        .filter_map(|raw| {
            let line = raw.trim_end_matches('\r');
            let name = line.strip_prefix(MONITOR_PREFIX)?;
            if name.trim().is_empty() || name.chars().any(char::is_control) {
                return None;
            }
            Some(Monitor {
                line: line.to_owned(),
                name: name.trim().to_owned(),
            })
        })
        .take(MAX_MONITORS)
        .collect()
}

/// What goes on stdout for a chosen monitor.
pub fn chosen_output(m: &Monitor) -> String {
    format!("{}\n", m.line)
}

/// Whether `pw_dump_json` (the output of `pw-dump`) has a running
/// `Video/Source` node that is not Pikko's own: a program sharing the
/// screen or a camera now. Best effort: unreadable output says false, and
/// says so on stderr.
pub fn is_shared(pw_dump_json: &str) -> bool {
    probe(pw_dump_json, None)
}

/// [`is_shared`], also leaving out nodes owned by process `own_pid` (the
/// shell's own, for computer control's guard).
pub fn probe(pw_dump_json: &str, own_pid: Option<u32>) -> bool {
    let parsed: serde_json::Value = match serde_json::from_str(pw_dump_json) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("pikko-shell: pw-dump output unreadable ({e}); not counting a share");
            return false;
        }
    };
    let Some(objects) = parsed.as_array() else {
        eprintln!("pikko-shell: pw-dump output is not a list; not counting a share");
        return false;
    };
    objects.iter().any(|o| {
        let info = &o["info"];
        let props = &info["props"];
        let class = props["media.class"].as_str().unwrap_or("");
        let video = class == "Video/Source" || class.starts_with("Video/Source/");
        let running = info["state"].as_str() == Some("running");
        let pid = match &props["application.process.id"] {
            serde_json::Value::Number(n) => n.as_u64(),
            serde_json::Value::String(s) => s.parse().ok(),
            _ => None,
        };
        let own_pid = own_pid.is_some() && pid == own_pid.map(u64::from);
        video && running && !own_pid && !is_pikko_own(props)
    })
}

/// A node Pikko's own programs made (their name or binary starts with
/// `pikko`), which is never a share by another program.
fn is_pikko_own(props: &serde_json::Value) -> bool {
    [
        "application.process.binary",
        "application.name",
        "node.name",
    ]
    .iter()
    .filter_map(|k| props[*k].as_str())
    .any(|v| {
        let base = v.rsplit('/').next().unwrap_or(v).to_ascii_lowercase();
        base.starts_with("pikko")
    })
}
