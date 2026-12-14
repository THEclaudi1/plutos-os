//! The OnlyOffice hand-off: for heavy editing, Docs, Sheets and Slides can
//! open a copy of the current document in OnlyOffice (Flatpak, x86_64 only,
//! not preinstalled, about 400 MB).
//!
//! - The module exports the saved document to a temporary Office copy
//!   (`pikko-export`, fixed command line) in `$XDG_RUNTIME_DIR/pikko/
//!   office-handoff/`, then runs the fixed argv [`handoff_argv`] builds. A
//!   page names neither a path nor a program.
//! - The copy is not synced back (v1); the page says so before it opens.
//! - If OnlyOffice is not installed the page is told, offers the install, and
//!   **Install** only opens the App store on that app's page
//!   (`pikko-app store --detail flatpak:org.onlyoffice.desktopeditors`). The
//!   install itself is the store's normal one (`apps.install` and the dock
//!   approval); these modules have no install right of their own.
//! - Nothing here sends text anywhere: the copy stays on this computer.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

/// OnlyOffice's Flatpak application id.
pub const APP_ID: &str = "org.onlyoffice.desktopeditors";
/// The `--detail` argument that opens the store on OnlyOffice's page (fixed).
pub const STORE_DETAIL: &str = "flatpak:org.onlyoffice.desktopeditors";
/// Where the installed Flatpak program is (fixed; nothing is searched for).
pub const FLATPAK_PROGRAM: &str = "/usr/bin/flatpak";
/// Where the app host program is (fixed).
pub const PIKKO_APP_PROGRAM: &str = "/usr/bin/pikko-app";
/// Where the installed app-source helper is (fixed).
pub const HELPER_PROGRAM: &str = "/usr/libexec/pikko/pikko-appsrc-helper";

pub const INSTALL_QUESTION: &str = "Heavy editing uses OnlyOffice. It's about 400 MB. Install it?";
pub const NOT_AVAILABLE: &str = "OnlyOffice isn't available on this computer.";
pub const OPENS_A_COPY: &str =
    "This opens a copy in OnlyOffice. Changes you make there are not saved back to your document.";

const EXPORT_TIMEOUT: Duration = Duration::from_secs(120);
const LIST_TIMEOUT: Duration = Duration::from_secs(45);
const LIST_LIMIT: u64 = 16 * 1024 * 1024;
const MAX_NAMES: u32 = 99;
const GENERIC: &str = "Something went wrong. Please try again.";

/// Whether OnlyOffice is offered on this machine's architecture (x86_64 only;
/// arm64 is not verified).
pub fn supported_on(arch: &str) -> bool {
    arch == "x86_64"
}

/// The folder the copies go in, under the runtime directory.
pub fn handoff_dir(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("pikko").join("office-handoff")
}

/// The one command line that opens a copy: `flatpak run --user <app id>
/// <file>`. `file` must lie directly in the hand-off directory (`dir`) with
/// no `..`; if it does not, nothing is built and the list is empty, so there
/// is nothing to run.
pub fn handoff_argv(app_id: &str, dir: &Path, file: &Path) -> Vec<String> {
    let inside = file.parent() == Some(dir)
        && file.file_name().is_some()
        && !file
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir));
    if !inside || app_id != APP_ID {
        return Vec::new();
    }
    vec![
        "run".to_owned(),
        "--user".to_owned(),
        app_id.to_owned(),
        file.to_string_lossy().into_owned(),
    ]
}

/// The fixed argument list that opens the store on OnlyOffice's page.
pub fn store_argv() -> Vec<String> {
    vec![
        "store".to_owned(),
        "--detail".to_owned(),
        STORE_DETAIL.to_owned(),
    ]
}

/// A file name that is safe on its own: letters, digits, space, dash, dot and
/// underscore only; never empty.
fn safe_stem(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let t = t.trim().to_owned();
    if t.is_empty() {
        "document".to_owned()
    } else {
        t
    }
}

/// What a hand-off needs. The programs are fixed paths in production.
#[derive(Debug, Clone)]
pub struct Handoff {
    export_program: PathBuf,
    flatpak: PathBuf,
    pikko_app: PathBuf,
    helper: PathBuf,
    arch: &'static str,
}

impl Handoff {
    pub fn new(export_program: PathBuf) -> Handoff {
        Handoff {
            export_program,
            flatpak: PathBuf::from(FLATPAK_PROGRAM),
            pikko_app: PathBuf::from(PIKKO_APP_PROGRAM),
            helper: PathBuf::from(HELPER_PROGRAM),
            arch: std::env::consts::ARCH,
        }
    }

    /// What the page asks before showing the button: `{ available, installed }`.
    /// Not available (not x86_64) means the page hides the button.
    pub async fn check(&self) -> Value {
        if !supported_on(self.arch) {
            return json!({ "available": false, "installed": false });
        }
        json!({ "available": true, "installed": self.installed().await })
    }

    /// Is OnlyOffice installed (asked of the app-source helper)? An answer
    /// that can't be had counts as "not installed".
    async fn installed(&self) -> bool {
        let Ok(mut child) = tokio::process::Command::new(&self.helper)
            .arg("installed")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
        else {
            return false;
        };
        let Some(stdout) = child.stdout.take() else {
            return false;
        };
        let read = async {
            let mut found = false;
            let mut lines = BufReader::new(stdout.take(LIST_LIMIT)).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                for item in v.get("ok").and_then(Value::as_array).into_iter().flatten() {
                    let app = item.get("app");
                    let id = app.and_then(|a| a.get("id")).and_then(Value::as_str);
                    let src = app.and_then(|a| a.get("source")).and_then(Value::as_str);
                    if id == Some(APP_ID) && src == Some("flatpak") {
                        found = true;
                    }
                }
            }
            found
        };
        let found = tokio::time::timeout(LIST_TIMEOUT, read)
            .await
            .unwrap_or(false);
        let _ = child.wait().await;
        found
    }

    /// Opens the store on OnlyOffice's page (fixed argument; the person
    /// installs from there, with the dock approval).
    pub fn install(&self) -> Result<Value, String> {
        if !supported_on(self.arch) {
            return Err(NOT_AVAILABLE.to_owned());
        }
        self.launch(&self.pikko_app, &store_argv())?;
        Ok(json!({ "state": "store_opened" }))
    }

    /// Exports `input` (a saved document the module already checked) as
    /// `word` (`docx`, `xlsx` or `pptx`) into the hand-off folder and opens
    /// that copy in OnlyOffice. When OnlyOffice isn't installed, nothing is
    /// exported and the reply is `{ state: "not_installed", text }`.
    pub async fn open(&self, input: &Path, word: &str) -> Result<Value, String> {
        if !supported_on(self.arch) {
            return Err(NOT_AVAILABLE.to_owned());
        }
        if !matches!(word, "docx" | "xlsx" | "pptx") {
            return Err(GENERIC.to_owned());
        }
        if !self.installed().await {
            return Ok(json!({ "state": "not_installed", "text": INSTALL_QUESTION }));
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| "OnlyOffice can't be opened right now.".to_owned())?;
        let dir = handoff_dir(&runtime);
        make_private_dir(&dir)?;
        let base = safe_stem(
            &input
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let mut out = None;
        for n in 1..=MAX_NAMES {
            let name = if n == 1 {
                format!("{base}.{word}")
            } else {
                format!("{base} ({n}).{word}")
            };
            let candidate = dir.join(&name);
            if std::fs::symlink_metadata(&candidate).is_err() {
                out = Some((candidate, name));
                break;
            }
        }
        let Some((out, name)) = out else {
            return Err(
                "There are too many copies open already. Close some and try again.".to_owned(),
            );
        };
        // Fixed command line: input, format word, output. No `--replace`.
        let mut child = tokio::process::Command::new(&self.export_program)
            .arg(input)
            .arg(word)
            .arg(&out)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "Exporting isn't installed on this computer.".to_owned())?;
        let status = tokio::time::timeout(EXPORT_TIMEOUT, child.wait())
            .await
            .map_err(|_| "That took too long, so I stopped. Nothing was changed.".to_owned())?
            .map_err(|_| GENERIC.to_owned())?;
        if !status.success() {
            return Err("I couldn't make a copy to open. Your document wasn't changed.".to_owned());
        }
        let argv = handoff_argv(APP_ID, &dir, &out);
        if argv.is_empty() {
            return Err(GENERIC.to_owned());
        }
        self.launch(&self.flatpak, &argv)?;
        Ok(json!({ "state": "opened", "name": name, "text": OPENS_A_COPY }))
    }

    /// Starts `program args…` with no shell and no streams and lets it run;
    /// a task reaps it when it ends.
    fn launch(&self, program: &Path, args: &[String]) -> Result<(), String> {
        let mut child = tokio::process::Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "I couldn't start that.".to_owned())?;
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        Ok(())
    }
}

/// Makes `dir` (and its parents) and keeps it to this person only.
fn make_private_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|_| GENERIC.to_owned())?;
        let md = std::fs::symlink_metadata(dir).map_err(|_| GENERIC.to_owned())?;
        if !md.is_dir() {
            return Err(GENERIC.to_owned());
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| GENERIC.to_owned())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).map_err(|_| GENERIC.to_owned())
    }
}
