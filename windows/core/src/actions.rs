//! The only commands the assistant runs on Windows: a fixed table. No value
//! in any argv comes from outside, and each action needs a confirmation made
//! by the person pressing its button.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActionId {
    SuspendBitLocker,
    /// Same command as `DisableHibernation`: it turns off both.
    DisableFastStartup,
    DisableHibernation,
    SafeBootOn,
    SafeBootOff,
}

pub fn argv(a: ActionId) -> &'static [&'static str] {
    match a {
        ActionId::SuspendBitLocker => &["manage-bde", "-protectors", "-disable", "C:", "-RebootCount", "2"],
        ActionId::DisableFastStartup | ActionId::DisableHibernation => &["powercfg", "/hibernate", "off"],
        ActionId::SafeBootOn => &["bcdedit", "/set", "{current}", "safeboot", "minimal"],
        ActionId::SafeBootOff => &["bcdedit", "/deletevalue", "{current}", "safeboot"],
    }
}

/// The word the UI sends when the person confirms this action. It is only
/// compared, never passed on.
pub fn confirm_word(a: ActionId) -> &'static str {
    match a {
        ActionId::SuspendBitLocker => "confirm-suspend-bitlocker",
        ActionId::DisableFastStartup => "confirm-disable-fast-startup",
        ActionId::DisableHibernation => "confirm-disable-hibernation",
        ActionId::SafeBootOn => "confirm-safe-boot-on",
        ActionId::SafeBootOff => "confirm-safe-boot-off",
    }
}

/// Proof that the person confirmed one specific action.
#[derive(Debug, PartialEq, Eq)]
pub struct Confirmation(ActionId);

impl Confirmation {
    pub fn new(a: ActionId, word: &str) -> Option<Confirmation> {
        (word == confirm_word(a)).then_some(Confirmation(a))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ActionError {
    NeedsConfirmation,
    Failed(String),
}

/// Runs a fixed argv. The Windows backend starts the program directly (no
/// shell).
pub trait CommandRunner {
    fn run(&self, argv: &[&str]) -> Result<i32, String>;
}

pub struct SystemRunner;
impl CommandRunner for SystemRunner {
    fn run(&self, argv: &[&str]) -> Result<i32, String> {
        let (prog, args) = argv.split_first().ok_or("empty command")?;
        let st = std::process::Command::new(prog).args(args).status().map_err(|e| e.to_string())?;
        Ok(st.code().unwrap_or(-1))
    }
}

pub fn run_action(a: ActionId, token: Option<&Confirmation>, r: &dyn CommandRunner) -> Result<i32, ActionError> {
    match token {
        Some(Confirmation(t)) if *t == a => r.run(argv(a)).map_err(ActionError::Failed),
        _ => Err(ActionError::NeedsConfirmation),
    }
}

/// The back-up step before making room: done, or skipped on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backup {
    Acknowledged,
    Skipped,
}

impl Backup {
    pub fn acknowledged() -> Backup {
        Backup::Acknowledged
    }
    /// Skipping needs the exact words "I understand".
    pub fn skip(typed: &str) -> Result<Backup, &'static str> {
        if typed.trim() == "I understand" {
            Ok(Backup::Skipped)
        } else {
            Err("To skip the back-up, type: I understand")
        }
    }
}
