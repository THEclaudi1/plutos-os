//! What the guided app ("Make Pikko your desktop") may ask for. A fixed list of
//! calls; none carries a path, a command or a package name. Anything that changes
//! the system goes through the polkit-guarded helper.

use crate::helper_argv;
use crate::launcher::Launcher;
use crate::status::load_status;
use pikko_os_core::{Runner, facts_from_root, preflight};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertCall {
    Preflight,
    Start,
    Status,
    Undo,
    RemoveOldDesktop,
    Restart,
}

pub struct UiBackend<'a> {
    pub runner: &'a dyn Runner,
    pub launcher: &'a dyn Launcher,
    pub is_root: bool,
    /// `/` on a real system.
    pub facts_root: PathBuf,
    pub journal_path: PathBuf,
    pub progress_path: PathBuf,
    pub now_unix: u64,
}

impl UiBackend<'_> {
    pub fn handle(&self, c: ConvertCall) -> Result<Value, String> {
        match c {
            ConvertCall::Preflight => self.preflight(),
            ConvertCall::Start => self.launch("apply"),
            ConvertCall::Undo => self.launch("undo"),
            ConvertCall::Status => self.status(),
            ConvertCall::RemoveOldDesktop => {
                let st = load_status(&self.journal_path, self.now_unix)
                    .map_err(|e| format!("The conversion record could not be read: {e}"))?;
                if st.removal_offer.is_none() {
                    return Err("The old Ubuntu desktop can be removed once it has gone \
                        unused for 30 days."
                        .into());
                }
                self.launch("remove-gnome")
            }
            ConvertCall::Restart => {
                let argv = [
                    "busctl",
                    "call",
                    "org.freedesktop.login1",
                    "/org/freedesktop/login1",
                    "org.freedesktop.login1.Manager",
                    "Reboot",
                    "b",
                    "true",
                ];
                match self.runner.run(&argv) {
                    Ok(o) if o.status.success() => Ok(json!({"restarting": true})),
                    _ => Err(
                        "The computer could not restart itself. Please restart it from \
                        the power menu."
                            .into(),
                    ),
                }
            }
        }
    }

    fn launch(&self, sub: &str) -> Result<Value, String> {
        let argv = helper_argv(sub, self.is_root);
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        self.launcher
            .spawn(&refs)
            .map_err(|e| format!("Plutos could not start: {e}"))?;
        Ok(json!({"started": true}))
    }

    fn preflight(&self) -> Result<Value, String> {
        let facts = facts_from_root(&self.facts_root, self.runner)
            .map_err(|e| format!("Plutos could not look at this computer: {e}"))?;
        let words: Vec<String> = preflight(&facts).iter().map(|r| r.words()).collect();
        // `snapshots`: the disk can take one (the helper takes it first when so).
        Ok(json!({
            "ok": words.is_empty(),
            "refusals": words,
            "snapshots": facts.root_fstype == "btrfs",
        }))
    }

    fn status(&self) -> Result<Value, String> {
        let st = load_status(&self.journal_path, self.now_unix)
            .map_err(|e| format!("The conversion record could not be read: {e}"))?;
        let progress = std::fs::read_to_string(&self.progress_path)
            .ok()
            .and_then(|t| {
                t.lines()
                    .rev()
                    .find_map(|l| serde_json::from_str::<Value>(l).ok())
            });
        Ok(json!({"status": st, "progress": progress}))
    }
}
