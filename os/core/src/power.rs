//! The one power rule (R12), shared by the converter and the installer.

use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PowerFacts {
    pub has_battery: bool,
    pub on_ac: bool,
    pub battery_percent: Option<u8>,
}

/// True when the computer has no real battery, is on mains, or has more than
/// 50% charge.
pub fn power_ok(p: &PowerFacts) -> bool {
    !p.has_battery || p.on_ac || p.battery_percent > Some(50)
}

/// Mains, or no battery at all.
pub fn on_power(p: &PowerFacts) -> bool {
    !p.has_battery || p.on_ac
}

fn read_trim(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// Reads `<root>/sys/class/power_supply/*`. A `Battery` whose `scope` is
/// `Device` (mouse, headset) does not count. No directory means no battery.
pub fn power_facts_from(root: &Path) -> PowerFacts {
    let dir = root.join("sys/class/power_supply");
    let mut facts = PowerFacts::default();
    let Ok(entries) = fs::read_dir(&dir) else {
        return facts;
    };
    for e in entries.flatten() {
        let p = e.path();
        let Some(kind) = read_trim(&p.join("type")) else {
            continue;
        };
        match kind.as_str() {
            "Battery" => {
                if read_trim(&p.join("scope")).as_deref() == Some("Device") {
                    continue;
                }
                facts.has_battery = true;
                if let Some(c) = read_trim(&p.join("capacity")).and_then(|s| s.parse::<u8>().ok()) {
                    // With two batteries, the lower one decides.
                    facts.battery_percent = Some(facts.battery_percent.map_or(c, |o| o.min(c)));
                }
            }
            "Mains" | "USB" | "USB_PD" | "USB_C"
                if read_trim(&p.join("online")).as_deref() == Some("1") =>
            {
                facts.on_ac = true;
            }
            _ => {}
        }
    }
    facts
}
