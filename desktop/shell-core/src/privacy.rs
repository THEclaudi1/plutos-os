//! Privacy dots: when the camera or the microphone is in use, the menu bar
//! shows a small dot, and a click on it says which app is using it. No GTK and
//! no bus here: the rules, from what PipeWire says to what the bar shows.
//!
//! - The reading is `pw-dump`'s JSON (the same tool the sound outputs use). A
//!   microphone is in use when a capture stream (`Stream/Input/Audio`) is
//!   running; a camera when a video capture stream (`Stream/Input/Video`) is.
//!   A stream that only meters another (`stream.monitor`) is not an app
//!   listening, and a paused (idle or suspended) one is not in use.
//! - The camera may also be open on the device itself with no stream of an
//!   app on it (a `Video/Source` node running): then it is in use by "An app".
//! - The camera the Plutos Camera app opens is the portal's PipeWire remote
//!   on this same daemon, so its stream shows here like any other, named
//!   "Camera".
//! - App names are outside text: made plain, short, and only ever shown as
//!   text nodes. At most [`MAX_APPS`] are listed for each.
//! - A reading that fails keeps the last answer for two more tries, so a
//!   slow tool never makes a dot blink; a third failure in a row means nothing
//!   can be seen, and the dots go.

use serde_json::Value;

use crate::menubar::plain_text;

/// An app's name is cut to this many characters.
pub const MAX_APP_NAME: usize = 32;
/// The most apps listed for the camera, and for the microphone.
pub const MAX_APPS: usize = 6;
/// What the dot says when no app can be named.
pub const SOMEONE: &str = "An app";
/// Readings that may fail in a row before the dots go.
pub const FAILURES_ALLOWED: u8 = 2;

/// Who is using what now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrivacyUse {
    /// The apps using the camera.
    pub camera: Vec<String>,
    /// The apps using the microphone.
    pub microphone: Vec<String>,
}

impl PrivacyUse {
    pub fn is_idle(&self) -> bool {
        self.camera.is_empty() && self.microphone.is_empty()
    }
}

/// Where a reading comes from. The shell's is `pw-dump`; tests give a fake
/// one that says what they want, in order.
pub trait PrivacySource {
    /// `pw-dump`'s JSON now, or `None` when it could not be read.
    fn read(&mut self) -> Option<String>;
}

/// An app as people know it: Plutos's own app ids lose their prefix
/// (`org.pikkoos.Camera`, `pikko-camera` are "Camera"); any other name is
/// left as the app gave it. Always plain text, never empty.
pub fn friendly(raw: &str) -> String {
    let plain = plain_text(raw, MAX_APP_NAME);
    let lower = plain.to_lowercase();
    let own = ["org.pikkoos.", "pikko-", "plutos-"]
        .iter()
        .find_map(|p| lower.strip_prefix(p))
        .filter(|rest| !rest.is_empty());
    let shown = match own {
        Some(rest) => {
            let spaced = rest.replace(['-', '_', '.'], " ");
            let mut c = spaced.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
        None => plain,
    };
    if shown.trim().is_empty() {
        SOMEONE.to_owned()
    } else {
        shown
    }
}

fn running(node: &Value) -> bool {
    node["info"]["state"] == "running"
}

fn is_true(v: &Value) -> bool {
    matches!(v, Value::Bool(true)) || v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true"))
}

/// The name an app gave its stream, best first.
fn app_of(props: &Value) -> String {
    [
        "application.name",
        "application.process.binary",
        "pipewire.access.portal.app_id",
        "node.name",
    ]
    .iter()
    .filter_map(|k| props[*k].as_str())
    .map(friendly)
    .find(|s| s != SOMEONE)
    .unwrap_or_else(|| SOMEONE.to_owned())
}

fn add(list: &mut Vec<String>, name: String) {
    if list.len() < MAX_APPS && !list.contains(&name) {
        list.push(name);
    }
}

/// Who is using the camera and the microphone in `pw-dump`'s JSON. Anything
/// unreadable is idle.
pub fn parse(json: &str) -> PrivacyUse {
    let Ok(Value::Array(objects)) = serde_json::from_str::<Value>(json) else {
        return PrivacyUse::default();
    };
    let mut out = PrivacyUse::default();
    let mut camera_open_on_device = false;
    for o in &objects {
        if o["type"] != "PipeWire:Interface:Node" || !running(o) {
            continue;
        }
        let props = &o["info"]["props"];
        match props["media.class"].as_str() {
            Some("Stream/Input/Audio") if !is_true(&props["stream.monitor"]) => {
                add(&mut out.microphone, app_of(props));
            }
            Some("Stream/Input/Video") => add(&mut out.camera, app_of(props)),
            Some("Video/Source") => camera_open_on_device = true,
            _ => {}
        }
    }
    if camera_open_on_device && out.camera.is_empty() {
        out.camera.push(SOMEONE.to_owned());
    }
    out
}

/// Follows readings and says when what the bar shows must change.
#[derive(Debug, Clone, Default)]
pub struct PrivacyWatch {
    last: PrivacyUse,
    failed: u8,
}

impl PrivacyWatch {
    pub fn new() -> Self {
        PrivacyWatch::default()
    }

    /// What the bar shows now.
    pub fn now(&self) -> &PrivacyUse {
        &self.last
    }

    /// Takes one reading from `source`; the new answer when it differs from
    /// the one before, else `None`.
    pub fn poll(&mut self, source: &mut dyn PrivacySource) -> Option<PrivacyUse> {
        let next = match source.read() {
            Some(json) => {
                self.failed = 0;
                parse(&json)
            }
            None => {
                self.failed = self.failed.saturating_add(1);
                if self.failed <= FAILURES_ALLOWED {
                    return None;
                }
                PrivacyUse::default()
            }
        };
        (next != self.last).then(|| {
            self.last = next.clone();
            next
        })
    }
}
