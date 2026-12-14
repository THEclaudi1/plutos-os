//! Settings' Apps page: default apps, apps that start at sign-in, and the
//! permissions apps were given.
//!
//! Rules this module keeps:
//! - A default can be set only to an app GIO lists for that kind of file; the
//!   page names an app by its desktop id, never by a path or a command.
//! - Start at sign-in: only an id from the installed application list is
//!   accepted, and only the person's own `~/.config/autostart` is written.
//!   Turning off a system entry writes a copy there with `Hidden=true`
//!   (the session reads that as an override). An existing user entry is
//!   switched with `Hidden=` and never deleted. The helpers Pikko needs
//!   ([`SYSTEM_ALLOW`]) are listed as locked and refuse a change.
//! - Permissions are read from the portal's permission store (tables
//!   `devices`, `location`, `notifications`, `screenshot`). The page can only
//!   take a permission away, one table at a time; it never grants one.
//! - Nothing is installed from here (the App Store is a separate piece).
//! - App names are cleaned.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use gio::prelude::*;
use pikko_app_bridge::{
    AppChoice, AppsDefaultsReply, AppsPermissionsReply, AppsStartupReply, DefaultKind, DefaultRow,
    PermApp, PermGrant, PermTable, StartupRow,
};
use pikko_shell_core::autostart::{
    DesktopEntry, SYSTEM_ALLOW, ShowIn, entry_from_desktop_file, select,
};
use pikko_syscore::text::clean_label;
use serde_json::Value;

const NOT_AN_APP: &str = "That isn't an app on this computer.";
const NOT_A_CHOICE: &str = "That app can't open this kind of file.";
const NOT_SAVED: &str = "I couldn't save that change.";
const LOCKED: &str = "Plutos needs that one to start.";
const LIST_FAILED: &str = "I couldn't make the list of apps.";
const NO_STORE: &str = "I can't reach the permission list.";
const NOT_GIVEN: &str = "That app doesn't have that permission.";

const NAME_MAX: usize = 40;
const MAX_ENTRIES: usize = 500;
const MAX_FILE: u64 = 64 * 1024;
const MAX_CANDIDATES: usize = 100;

/// Kind, row label, and the file types set together (the first is read).
const KINDS: &[(DefaultKind, &str, &[&str])] = &[
    (
        DefaultKind::Browser,
        "Web browser",
        &["x-scheme-handler/https", "x-scheme-handler/http"],
    ),
    (DefaultKind::Mail, "Email", &["x-scheme-handler/mailto"]),
    (DefaultKind::Music, "Music player", &["audio/mpeg"]),
    (DefaultKind::Pdf, "PDF viewer", &["application/pdf"]),
    (DefaultKind::Text, "Text editor", &["text/plain"]),
    (DefaultKind::Folders, "File manager", &["inode/directory"]),
];

fn kind_info(kind: DefaultKind) -> (&'static str, &'static [&'static str]) {
    let (_, label, mimes) = KINDS
        .iter()
        .find(|(k, _, _)| *k == kind)
        .expect("every kind is listed");
    (*label, *mimes)
}

/// The portal permission tables and what a grant in each is called.
const TABLES: &[(PermTable, &str)] = &[
    (PermTable::Devices, "devices"),
    (PermTable::Location, "location"),
    (PermTable::Notifications, "notifications"),
    (PermTable::Screenshot, "screenshot"),
];

fn table_name(t: PermTable) -> &'static str {
    TABLES
        .iter()
        .find(|(k, _)| *k == t)
        .map(|(_, n)| *n)
        .unwrap_or("")
}

/// The plain label of a resource in a table (`None`: not one the page shows).
fn grant_label(table: PermTable, resource: &str) -> Option<&'static str> {
    match (table, resource) {
        (PermTable::Devices, "camera") => Some("Camera"),
        (PermTable::Devices, "microphone") => Some("Microphone"),
        (PermTable::Devices, "speakers") => Some("Speakers"),
        (PermTable::Location, _) => Some("Location"),
        (PermTable::Notifications, _) => Some("Notifications"),
        (PermTable::Screenshot, _) => Some("Screenshots"),
        _ => None,
    }
}

/// Whether the stored values of one app in one table mean "allowed".
fn is_granted(table: PermTable, perms: &[String]) -> bool {
    let Some(first) = perms.first() else {
        return false;
    };
    match table {
        PermTable::Location => !matches!(first.as_str(), "NONE" | "0" | "no" | "ask"),
        _ => first == "yes",
    }
}

/// The installed apps GIO lists as one kind of file's handlers: desktop id
/// (without `.desktop`) and name.
pub trait MimePort {
    fn candidates(&self, mime: &str) -> Vec<(String, String)>;
    fn current(&self, mime: &str) -> Option<String>;
    fn set(&self, mime: &str, desktop_id: &str) -> Result<(), String>;
}

fn bare(id: &str) -> &str {
    id.strip_suffix(".desktop").unwrap_or(id)
}

pub struct GioMime;

impl MimePort for GioMime {
    fn candidates(&self, mime: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = gio::AppInfo::all_for_type(mime)
            .into_iter()
            .filter(|a| a.should_show())
            .filter_map(|a| {
                let id = a.id()?;
                let id = bare(id.as_str());
                let name = clean_label(a.name().as_str(), NAME_MAX);
                (!id.is_empty() && !name.trim().is_empty()).then(|| (id.to_owned(), name))
            })
            .collect();
        out.sort_by_key(|(id, name)| (name.to_lowercase(), id.clone()));
        out.dedup_by(|a, b| a.0 == b.0);
        out.truncate(MAX_CANDIDATES);
        out
    }

    fn current(&self, mime: &str) -> Option<String> {
        let a = gio::AppInfo::default_for_type(mime, false)?;
        Some(bare(a.id()?.as_str()).to_owned())
    }

    fn set(&self, mime: &str, desktop_id: &str) -> Result<(), String> {
        let want = format!("{desktop_id}.desktop");
        let app = gio::AppInfo::all_for_type(mime)
            .into_iter()
            .find(|a| a.id().is_some_and(|i| i.as_str() == want))
            .ok_or_else(|| NOT_A_CHOICE.to_owned())?;
        app.set_as_default_for_type(mime)
            .map_err(|_| NOT_SAVED.to_owned())
    }
}

/// An installed app the person can start at sign-in.
#[derive(Clone)]
pub struct StartApp {
    pub id: String,
    pub name: String,
    /// The app's `Exec` line, as its launcher has it.
    pub exec: String,
}

pub type StartApps = Rc<dyn Fn() -> Vec<StartApp>>;

/// Every app GIO lists (even ones without a menu entry), for the ids a
/// startup change may name.
pub fn start_apps() -> Vec<StartApp> {
    let mut out: Vec<StartApp> = gio::AppInfo::all()
        .into_iter()
        .filter_map(|a| {
            let id = a.id()?;
            let id = bare(id.as_str()).to_owned();
            let exec = a.commandline()?.to_string_lossy().into_owned();
            let name = clean_label(a.name().as_str(), NAME_MAX);
            let name = if name.trim().is_empty() {
                id.clone()
            } else {
                name
            };
            (!id.is_empty()).then_some(StartApp { id, name, exec })
        })
        .collect();
    out.sort_by_key(|a| (a.name.to_lowercase(), a.id.clone()));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// One portal permission store entry for an app.
pub struct StoredGrant {
    pub resource: String,
    pub app_id: String,
    pub perms: Vec<String>,
}

/// The portal's permission store.
#[async_trait(?Send)]
pub trait PermPort {
    /// Every app's entries in one table (empty when the table is absent).
    async fn table(&self, table: &str) -> Result<Vec<StoredGrant>, String>;
    /// Removes one app's entry for one resource of a table.
    async fn delete(&self, table: &str, resource: &str, app_id: &str) -> Result<(), String>;
}

const STORE: &str = "org.freedesktop.impl.portal.PermissionStore";
const STORE_PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";

pub struct PortalStore;

impl PortalStore {
    async fn proxy() -> Result<zbus::Proxy<'static>, String> {
        let conn = zbus::Connection::session().await.map_err(|e| {
            gio::glib::g_debug!("pikko-settings", "session bus: {e}");
            NO_STORE.to_owned()
        })?;
        zbus::proxy::Builder::new(&conn)
            .destination(STORE)
            .path(STORE_PATH)
            .interface(STORE)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|_| NO_STORE.to_owned())
    }
}

#[async_trait(?Send)]
impl PermPort for PortalStore {
    async fn table(&self, table: &str) -> Result<Vec<StoredGrant>, String> {
        let p = Self::proxy().await?;
        // A table nobody has written to yet does not exist: no grants.
        let Ok(ids) = p.call::<_, _, Vec<String>>("List", &(table,)).await else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for resource in ids {
            let Ok((perms, _data)) = p
                .call::<_, _, (
                    std::collections::HashMap<String, Vec<String>>,
                    zbus::OwnedVariant,
                )>("Lookup", &(table, resource.as_str()))
                .await
            else {
                continue;
            };
            for (app_id, perms) in perms {
                out.push(StoredGrant {
                    resource: resource.clone(),
                    app_id,
                    perms,
                });
            }
        }
        Ok(out)
    }

    async fn delete(&self, table: &str, resource: &str, app_id: &str) -> Result<(), String> {
        let p = Self::proxy().await?;
        p.call::<_, _, ()>("DeletePermission", &(table, resource, app_id))
            .await
            .map_err(|e| {
                gio::glib::g_debug!("pikko-settings", "DeletePermission: {e}");
                NOT_SAVED.to_owned()
            })
    }
}

pub struct Apps {
    mime: Rc<dyn MimePort>,
    perms: Rc<dyn PermPort>,
    start_apps: StartApps,
    /// `~/.config/autostart`.
    user_dir: PathBuf,
    /// The system autostart folders (`/etc/xdg/autostart`, ...).
    system_dirs: Vec<PathBuf>,
}

/// The names in `XDG_CURRENT_DESKTOP`, for `OnlyShowIn=`/`NotShowIn=`.
fn current_desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A file's text, at most [`MAX_FILE`] bytes, `None` when it can't be read as
/// text.
fn read_small(path: &Path) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// The `Name=` of a `[Desktop Entry]`, cleaned.
fn file_name_of(text: &str) -> Option<String> {
    let mut in_main = false;
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with('[') {
            in_main = line.trim_end() == "[Desktop Entry]";
            continue;
        }
        if in_main && let Some(v) = line.strip_prefix("Name=") {
            let v = clean_label(v.trim(), NAME_MAX);
            return (!v.trim().is_empty()).then_some(v);
        }
    }
    None
}

/// The `.desktop` files of one folder as (id, text), in name order.
fn scan(dir: &Path) -> Vec<(String, String)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".desktop") && n.len() > ".desktop".len())
        .collect();
    names.sort();
    names.truncate(MAX_ENTRIES);
    names
        .into_iter()
        .filter_map(|n| {
            let text = read_small(&dir.join(&n))?;
            Some((n[..n.len() - ".desktop".len()].to_owned(), text))
        })
        .collect()
}

/// `text` with its `Hidden=` and `X-GNOME-Autostart-enabled=` lines taken out
/// of the main group, and `Hidden=true` put first in it when `hidden`.
fn with_hidden(text: &str, hidden: bool) -> String {
    let mut out = String::new();
    let mut in_main = false;
    let mut seen_main = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('[') {
            in_main = t.trim_end() == "[Desktop Entry]";
            out.push_str(line);
            out.push('\n');
            if in_main && !seen_main {
                seen_main = true;
                if hidden {
                    out.push_str("Hidden=true\n");
                }
            }
            continue;
        }
        if in_main
            && let Some((k, _)) = t.split_once('=')
            && matches!(k.trim_end(), "Hidden" | "X-GNOME-Autostart-enabled")
        {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !seen_main {
        let mut head = String::from("[Desktop Entry]\nType=Application\n");
        if hidden {
            head.push_str("Hidden=true\n");
        }
        head.push_str(&out);
        return head;
    }
    out
}

fn entry_text(app: &StartApp, hidden: bool) -> Result<String, String> {
    let one_line = |s: &str| !s.chars().any(char::is_control);
    if app.exec.trim().is_empty() || !one_line(&app.exec) || !one_line(&app.name) {
        return Err(NOT_SAVED.to_owned());
    }
    let mut t = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={}\n",
        app.name, app.exec
    );
    if hidden {
        t.push_str("Hidden=true\n");
    }
    Ok(t)
}

/// Writes a file next to its place and renames it over.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or_else(|| NOT_SAVED.to_owned())?;
    std::fs::create_dir_all(dir).map_err(|_| NOT_SAVED.to_owned())?;
    let tmp = dir.join(format!(
        ".{}.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    std::fs::write(&tmp, text.as_bytes()).map_err(|_| NOT_SAVED.to_owned())?;
    std::fs::rename(&tmp, path).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        NOT_SAVED.to_owned()
    })
}

impl Apps {
    pub fn new(
        mime: Rc<dyn MimePort>,
        perms: Rc<dyn PermPort>,
        start_apps: StartApps,
        user_dir: PathBuf,
        system_dirs: Vec<PathBuf>,
    ) -> Apps {
        Apps {
            mime,
            perms,
            start_apps,
            user_dir,
            system_dirs,
        }
    }

    pub fn production() -> Apps {
        let mut system_dirs: Vec<PathBuf> = gio::glib::system_config_dirs()
            .into_iter()
            .map(|d| d.join("autostart"))
            .collect();
        if system_dirs.is_empty() {
            system_dirs.push(PathBuf::from("/etc/xdg/autostart"));
        }
        Apps::new(
            Rc::new(GioMime),
            Rc::new(PortalStore),
            Rc::new(start_apps),
            gio::glib::user_config_dir().join("autostart"),
            system_dirs,
        )
    }

    // ---- Defaults ----

    fn defaults(&self) -> Result<Value, String> {
        let rows = KINDS
            .iter()
            .map(|(kind, label, mimes)| DefaultRow {
                kind: *kind,
                label: (*label).to_owned(),
                current: self.mime.current(mimes[0]),
                candidates: self
                    .mime
                    .candidates(mimes[0])
                    .into_iter()
                    .map(|(desktop_id, name)| AppChoice { desktop_id, name })
                    .collect(),
            })
            .collect();
        serde_json::to_value(AppsDefaultsReply { rows }).map_err(|_| LIST_FAILED.to_owned())
    }

    /// `AppsDefaultsList`.
    pub fn defaults_list(&self) -> Result<Value, String> {
        self.defaults()
    }

    /// `AppsDefaultSet`: only an app listed for the kind.
    pub fn default_set(&self, kind: DefaultKind, desktop_id: &str) -> Result<Value, String> {
        let id = bare(desktop_id);
        let (_, mimes) = kind_info(kind);
        if !self.mime.candidates(mimes[0]).iter().any(|(i, _)| i == id) {
            return Err(NOT_A_CHOICE.into());
        }
        for mime in mimes {
            // The other types of a kind (plain http) are best effort.
            match self.mime.set(mime, id) {
                Ok(()) => {}
                Err(e) if *mime == mimes[0] => return Err(e),
                Err(_) => {}
            }
        }
        self.defaults()
    }

    // ---- Start at sign-in ----

    fn startup(&self) -> Result<Value, String> {
        let desktops = current_desktops();
        let desk: Vec<&str> = desktops.iter().map(String::as_str).collect();
        let apps = (self.start_apps)();
        let name_of = |id: &str, text: &str| -> String {
            apps.iter()
                .find(|a| a.id == id)
                .map(|a| a.name.clone())
                .or_else(|| file_name_of(text))
                .unwrap_or_else(|| clean_label(id, NAME_MAX))
        };
        let user_files = scan(&self.user_dir);
        let user: Vec<DesktopEntry> = user_files
            .iter()
            .map(|(id, t)| entry_from_desktop_file(id, t, ShowIn::Check(&desk)))
            .collect();
        let mut system: Vec<DesktopEntry> = Vec::new();
        let mut system_files: Vec<(String, String)> = Vec::new();
        for dir in &self.system_dirs {
            for (id, t) in scan(dir) {
                if system.iter().all(|e| e.id != id) {
                    system.push(entry_from_desktop_file(
                        &id,
                        &t,
                        ShowIn::IgnoreOnlyShowIn(&desk),
                    ));
                    system_files.push((id, t));
                }
            }
        }
        let started = select(&user, &system, SYSTEM_ALLOW);
        let mut rows: Vec<StartupRow> = Vec::new();
        for (id, text) in &system_files {
            if SYSTEM_ALLOW.contains(&id.as_str()) {
                rows.push(StartupRow {
                    desktop_id: id.clone(),
                    name: name_of(id, text),
                    on: started.contains(id),
                    locked: true,
                });
            }
        }
        for ((id, text), entry) in user_files.iter().zip(&user) {
            if SYSTEM_ALLOW.contains(&id.as_str()) {
                continue;
            }
            rows.push(StartupRow {
                desktop_id: id.clone(),
                name: name_of(id, text),
                on: !entry.hidden,
                locked: false,
            });
        }
        rows.sort_by_key(|r| (!r.locked, r.name.to_lowercase(), r.desktop_id.clone()));
        let addable = apps
            .iter()
            .filter(|a| rows.iter().all(|r| r.desktop_id != a.id))
            .filter(|a| !SYSTEM_ALLOW.contains(&a.id.as_str()))
            .map(|a| AppChoice {
                desktop_id: a.id.clone(),
                name: a.name.clone(),
            })
            .collect();
        serde_json::to_value(AppsStartupReply {
            apps: rows,
            addable,
        })
        .map_err(|_| LIST_FAILED.to_owned())
    }

    /// `AppsStartupList`.
    pub fn startup_list(&self) -> Result<Value, String> {
        self.startup()
    }

    /// `AppsStartupSet`: an id from the installed list only; the person's own
    /// autostart folder is the only place written.
    pub fn startup_set(&self, desktop_id: &str, on: bool) -> Result<Value, String> {
        let id = bare(desktop_id);
        let app = (self.start_apps)()
            .into_iter()
            .find(|a| a.id == id)
            .ok_or_else(|| NOT_AN_APP.to_owned())?;
        if SYSTEM_ALLOW.contains(&app.id.as_str()) {
            return Err(LOCKED.into());
        }
        let path = self.user_dir.join(format!("{}.desktop", app.id));
        let existing = read_small(&path);
        if on {
            let text = match existing {
                Some(t) => with_hidden(&t, false),
                None => entry_text(&app, false)?,
            };
            write_atomic(&path, &text)?;
        } else if let Some(t) = existing {
            write_atomic(&path, &with_hidden(&t, true))?;
        } else if self
            .system_dirs
            .iter()
            .any(|d| d.join(format!("{}.desktop", app.id)).exists())
        {
            // The system's entry is turned off by a hidden copy of the
            // person's own.
            write_atomic(&path, &entry_text(&app, true)?)?;
        }
        // Else: no entry anywhere, already off.
        self.startup()
    }

    // ---- Permissions ----

    async fn permissions(&self) -> Result<Value, String> {
        let installed = (self.start_apps)();
        let mut apps: Vec<PermApp> = Vec::new();
        for (table, name) in TABLES {
            for g in self.perms.table(name).await? {
                let Some(label) = grant_label(*table, &g.resource) else {
                    continue;
                };
                if !is_granted(*table, &g.perms) {
                    continue;
                }
                let idx = match apps.iter().position(|a| a.app_id == g.app_id) {
                    Some(i) => i,
                    None => {
                        let bare_id = bare(&g.app_id);
                        let display = installed
                            .iter()
                            .find(|a| a.id == bare_id)
                            .map(|a| a.name.clone())
                            .unwrap_or_else(|| clean_label(bare_id, NAME_MAX));
                        // The portal's id for an app that is not a program of
                        // its own is empty: that is any app outside a sandbox.
                        let display = if display.trim().is_empty() {
                            "Other apps".to_owned()
                        } else {
                            display
                        };
                        apps.push(PermApp {
                            app_id: g.app_id.clone(),
                            name: display,
                            grants: Vec::new(),
                        });
                        apps.len() - 1
                    }
                };
                if apps[idx]
                    .grants
                    .iter()
                    .all(|x| x.table != *table || x.label != label)
                {
                    apps[idx].grants.push(PermGrant {
                        table: *table,
                        label: label.to_owned(),
                    });
                }
            }
        }
        apps.sort_by_key(|a| (a.name.to_lowercase(), a.app_id.clone()));
        serde_json::to_value(AppsPermissionsReply { apps }).map_err(|_| LIST_FAILED.to_owned())
    }

    /// `AppsPermissions`.
    pub async fn permissions_list(&self) -> Result<Value, String> {
        self.permissions().await
    }

    /// `AppsRevoke`: removes the app's entries in that one table, only when
    /// the store has them now; nothing is ever granted.
    pub async fn revoke(&self, app_id: &str, table: PermTable) -> Result<Value, String> {
        let name = table_name(table);
        let mine: Vec<String> = self
            .perms
            .table(name)
            .await?
            .into_iter()
            .filter(|g| g.app_id == app_id)
            .map(|g| g.resource)
            .collect();
        if mine.is_empty() {
            return Err(NOT_GIVEN.into());
        }
        for resource in mine {
            self.perms.delete(name, &resource, app_id).await?;
        }
        self.permissions().await
    }
}
