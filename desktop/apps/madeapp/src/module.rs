//! One made app's runtime: bound to one id, serving its current version.

use std::cell::Cell;
use std::fs;
use std::time::{Duration, Instant};

use pikko_app_bridge::AppCall;
use pikko_genapp::{Capability, Manifest, Store};
use serde_json::{Value, json};

use crate::runtime::{DataDir, DataError};

/// The longest banner text, in characters.
pub const MAX_NOTIFY_CHARS: usize = 200;
/// The least time between two banners from one app.
pub const NOTIFY_EVERY: Duration = Duration::from_secs(2);

/// The only files a page may ask for, with their types.
const FILES: [(&str, &str); 3] = [
    ("index.html", "text/html"),
    ("app.css", "text/css"),
    ("app.js", "text/javascript"),
];

/// What the host adds to every made app's page: its own style, the capability
/// API (built into the host, at one fixed address) and then the app's script.
const INJECT: &str = concat!(
    "<link rel=\"stylesheet\" href=\"app.css\">",
    "<script defer src=\"pikko://app/made/capability.js\"></script>",
    "<script defer src=\"app.js\"></script>",
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MadeError {
    /// The id is not an app in the store.
    NotFound,
}

impl std::fmt::Display for MadeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("I can't find that app.")
    }
}

impl std::error::Error for MadeError {}

/// What a call asks the host to do next.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    /// Answer the page with this.
    Reply(Value),
    /// Show a banner (plain text) under `app`'s name, then answer with null.
    Banner { app: String, text: String },
}

pub struct MadeAppModule {
    store: Store,
    id: Option<String>,
    last_banner: Cell<Option<Instant>>,
}

impl MadeAppModule {
    pub fn new(store: Store) -> Self {
        MadeAppModule {
            store,
            id: None,
            last_banner: Cell::new(None),
        }
    }

    /// Binds the module to one app. The id is checked against `Store::list`
    /// first, so only an app that exists (and so a valid id) is ever bound.
    pub fn bind(mut self, id: &str) -> Result<Self, MadeError> {
        if !self.store.list().iter().any(|a| a.id == id) {
            return Err(MadeError::NotFound);
        }
        self.id = Some(id.to_owned());
        Ok(self)
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    fn current_manifest(&self) -> Option<Manifest> {
        let id = self.id.as_deref()?;
        let v = self.store.current(id).ok()?;
        self.store.manifest(id, v).ok()
    }

    /// The window title: the app's name.
    pub fn name(&self) -> Option<String> {
        self.current_manifest().map(|m| m.name)
    }

    /// The page to load, relative to `pikko://app/made/`: the app's current
    /// version, read each time a view is made (so a revert shows on the next show).
    pub fn start_page(&self) -> Option<String> {
        let id = self.id.as_deref()?;
        let v = self.store.current(id).ok()?;
        Some(format!("{id}/{v}/index.html"))
    }

    /// A file of this app's, for the dynamic resolver. `key` is
    /// `made/<id>/<version>/<file>`; anything else (another app, a version
    /// that does not exist, a file not on the list, a link) is `None`.
    pub fn content(&self, key: &str) -> Option<(Vec<u8>, &'static str)> {
        let id = self.id.as_deref()?;
        let mut parts = key.strip_prefix("made/")?.split('/');
        let (kid, ver, file) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || kid != id {
            return None;
        }
        // Digits only, so "01", "+1" and "1e0" are not versions.
        if ver.is_empty() || !ver.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let version: u32 = ver.parse().ok()?;
        if !self.store.versions(id).ok()?.contains(&version) {
            return None;
        }
        let (_, mime) = FILES.iter().find(|(n, _)| *n == file)?;
        let path = self
            .store
            .app_dir(id)
            .ok()?
            .join("versions")
            .join(version.to_string())
            .join(file);
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let bytes = read_capped_content(&path)?;
        if file == "index.html" {
            let text = String::from_utf8(bytes).ok()?;
            return Some((with_host_tags(&text).into_bytes(), mime));
        }
        Some((bytes, mime))
    }

    fn data(&self, id: &str) -> Result<DataDir, String> {
        let m = self.current_manifest().ok_or("I can't find that app.")?;
        if !m.capabilities.contains(&Capability::Data) {
            return Err("This app isn't allowed to keep data.".into());
        }
        let dir = self
            .store
            .app_dir(id)
            .map_err(|_| "I can't find that app.".to_owned())?;
        Ok(DataDir::new(dir.join("data")))
    }

    /// One capability call. Every other call is refused.
    pub fn handle(&self, call: AppCall) -> Result<Done, String> {
        let id = self.id.as_deref().ok_or("This app isn't running.")?;
        let words = |e: DataError| e.words().to_owned();
        match call {
            AppCall::MadeDataGet { key } => {
                let v = self.data(id)?.get(&key).map_err(words)?;
                Ok(Done::Reply(json!({ "value": v })))
            }
            AppCall::MadeDataSet { key, value } => {
                self.data(id)?.set(&key, &value).map_err(words)?;
                Ok(Done::Reply(Value::Null))
            }
            AppCall::MadeDataList => {
                let keys = self.data(id)?.keys().map_err(words)?;
                Ok(Done::Reply(json!({ "keys": keys })))
            }
            AppCall::MadeNotify { text } => self.notify(&text, Instant::now()),
            _ => Err("This app can't do that.".into()),
        }
    }

    fn notify(&self, text: &str, now: Instant) -> Result<Done, String> {
        let m = self.current_manifest().ok_or("I can't find that app.")?;
        if !m.capabilities.contains(&Capability::Notify) {
            return Err("This app isn't allowed to show notifications.".into());
        }
        let text: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_NOTIFY_CHARS {
            return Err("A notification is 1 to 200 characters.".into());
        }
        if self
            .last_banner
            .get()
            .is_some_and(|t| now.duration_since(t) < NOTIFY_EVERY)
        {
            return Err("This app is sending notifications too fast.".into());
        }
        self.last_banner.set(Some(now));
        Ok(Done::Banner {
            app: m.name,
            text: text.to_owned(),
        })
    }
}

fn read_capped_content(path: &std::path::Path) -> Option<Vec<u8>> {
    // An app's three files add up to 1 MB at most; the value cap is lower, so
    // read these on their own terms.
    match fs::metadata(path) {
        Ok(m) if m.len() <= 1024 * 1024 => fs::read(path).ok(),
        _ => None,
    }
}

/// `index.html` with the host's tags added: before `</head>`, else before
/// `</body>`, else at the end.
fn with_host_tags(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let at = lower
        .find("</head>")
        .or_else(|| lower.rfind("</body>"))
        .unwrap_or(html.len());
    let mut out = String::with_capacity(html.len() + INJECT.len());
    out.push_str(&html[..at]);
    out.push_str(INJECT);
    out.push_str(&html[at..]);
    out
}
