//! What the hardware check screen may ask for. A fixed list of calls; none
//! carries a path, a command or any text. "Save results" saves what the last
//! check found, never something the page sends, and the host (which owns the
//! window) lets the person choose where, so the page never sees a path.
//! Nothing here sends anything anywhere.

use crate::probes::{check, check_with_sleep, results_text, verdict_label};
use crate::verdict::{Part, PartResult, Sys, Verdict};
use serde_json::{Value, json};
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HwCall {
    /// Look at the computer (everything except sleep and wake).
    Run,
    /// As `Run`, and also put the computer to sleep for ten seconds. The page
    /// asks the person first.
    RunSleepTest,
    /// Save the last results as a text file the person picks.
    SaveResults,
}

/// What a call answers with. `Results` goes to the page as it is. `Text` is
/// for the host to write where the person chooses; it is not sent to the page.
#[derive(Debug, Clone, PartialEq)]
pub enum HwReply {
    Results(Value),
    Text(String),
}

/// The name offered in the save dialog.
pub const SAVE_NAME: &str = "pikko-hardware-check.txt";

/// Keeps the last check, so Save writes what the person saw.
#[derive(Default)]
pub struct UiBackend {
    last: Mutex<Option<Vec<PartResult>>>,
}

impl UiBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle(&self, c: HwCall, sys: &dyn Sys) -> Result<HwReply, String> {
        match c {
            HwCall::Run => Ok(HwReply::Results(self.keep(check(sys)))),
            HwCall::RunSleepTest => Ok(HwReply::Results(self.keep(check_with_sleep(sys)))),
            HwCall::SaveResults => {
                let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
                match last.as_deref() {
                    Some(r) => Ok(HwReply::Text(results_text(r))),
                    None => Err("Check this computer first, then save the results.".into()),
                }
            }
        }
    }

    /// Keeps a check the host ran part by part, and answers with its rows.
    pub fn finish(&self, r: Vec<PartResult>) -> Value {
        self.keep(r)
    }

    fn keep(&self, r: Vec<PartResult>) -> Value {
        let v = view(&r);
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        v
    }
}

fn part_key(p: Part) -> &'static str {
    match p {
        Part::Cpu => "cpu",
        Part::Memory => "memory",
        Part::Storage => "storage",
        Part::Wifi => "wifi",
        Part::Bluetooth => "bluetooth",
        Part::Sound => "sound",
        Part::Camera => "camera",
        Part::Touchpad => "touchpad",
        Part::Displays => "displays",
        Part::Graphics => "graphics",
        Part::SleepWake => "sleep_wake",
        Part::Fingerprint => "fingerprint",
        Part::NetworkPrinters => "network_printers",
        Part::SecureBoot => "secure_boot",
        Part::FirmwareUpdates => "firmware_updates",
    }
}

fn verdict_key(v: Verdict) -> &'static str {
    match v {
        Verdict::Works => "works",
        Verdict::WorksAfterFix(_) => "works_after_fix",
        Verdict::WontWorkYet => "wont_work_yet",
    }
}

/// `{"rows":[{"part","label","verdict","verdict_label","words"}]}`: one row
/// per part, in the order the probes gave.
fn view(r: &[PartResult]) -> Value {
    let rows: Vec<Value> = r.iter().map(row).collect();
    json!({ "rows": rows })
}

/// One row, as the page shows it.
pub fn row(x: &PartResult) -> Value {
    json!({
        "part": part_key(x.part),
        "label": x.part.label(),
        "verdict": verdict_key(x.verdict),
        "verdict_label": verdict_label(x.verdict),
        "words": x.words,
    })
}
