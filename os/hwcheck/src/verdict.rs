//! The types every probe fills in, and the way probes look at the machine.

use serde::{Deserialize, Serialize};

/// The fifteen things the check reports on (spec 9.6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Part {
    Cpu,
    Memory,
    Storage,
    Wifi,
    Bluetooth,
    Sound,
    Camera,
    Touchpad,
    Displays,
    Graphics,
    SleepWake,
    Fingerprint,
    NetworkPrinters,
    SecureBoot,
    FirmwareUpdates,
}

impl Part {
    pub const ALL: [Part; 15] = [
        Part::Cpu,
        Part::Memory,
        Part::Storage,
        Part::Wifi,
        Part::Bluetooth,
        Part::Sound,
        Part::Camera,
        Part::Touchpad,
        Part::Displays,
        Part::Graphics,
        Part::SleepWake,
        Part::Fingerprint,
        Part::NetworkPrinters,
        Part::SecureBoot,
        Part::FirmwareUpdates,
    ];

    /// The name shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Part::Cpu => "Processor",
            Part::Memory => "Memory",
            Part::Storage => "Storage",
            Part::Wifi => "Wi-Fi",
            Part::Bluetooth => "Bluetooth",
            Part::Sound => "Sound",
            Part::Camera => "Camera",
            Part::Touchpad => "Touchpad",
            Part::Displays => "Screens",
            Part::Graphics => "Graphics",
            Part::SleepWake => "Sleep and wake",
            Part::Fingerprint => "Fingerprint reader",
            Part::NetworkPrinters => "Printers on your network",
            Part::SecureBoot => "Secure Boot",
            Part::FirmwareUpdates => "Updates for the computer itself",
        }
    }
}

/// The only fixes the installer applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fix {
    /// `ubuntu-drivers install`.
    NvidiaDriver,
    /// The newer (HWE) kernel package.
    NewerKernel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict {
    Works,
    WorksAfterFix(Fix),
    WontWorkYet,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartResult {
    pub part: Part,
    pub verdict: Verdict,
    pub words: String,
}

impl PartResult {
    pub fn new(part: Part, verdict: Verdict, words: impl Into<String>) -> Self {
        Self {
            part,
            verdict,
            words: words.into(),
        }
    }

    /// The probe could not look. Never a pass.
    pub fn unknown(part: Part) -> Self {
        Self::new(
            part,
            Verdict::WontWorkYet,
            format!(
                "Couldn't check the {} on this computer.",
                match part.label() {
                    // names, not words: "the Bluetooth", "the Wi-Fi"
                    l @ ("Bluetooth" | "Wi-Fi") => l.to_owned(),
                    l => l.to_lowercase(),
                }
            ),
        )
    }
}

/// How probes look at the machine. Tests use a fixture implementation.
///
/// `read` returns a file's text. For a directory it returns the entry names,
/// one per line (empty text for an empty directory). `None` means the path
/// is missing or unreadable.
///
/// `run` starts a program from a fixed argv and returns what it printed. It
/// is `Some` whenever the program started, whatever its exit status, and
/// `None` when it could not start.
pub trait Sys {
    fn read(&self, path: &str) -> Option<String>;
    fn run(&self, argv: &[&str]) -> Option<String>;
}
