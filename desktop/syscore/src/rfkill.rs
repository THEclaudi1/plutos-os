//! The kernel's radio switches (rfkill) for Bluetooth. BlueZ refuses to power an adapter whose
//! radio is soft-blocked (airplane mode, or a block remembered across boots), so turning
//! Bluetooth on clears the soft block first, as GNOME and KDE do. A hard block (a key or
//! switch on the computer) can't be cleared from software; it is only reported.

use std::path::Path;

/// Clears Bluetooth's soft block. Blocking: call it off the main loop. A failure (no `rfkill`,
/// no access to /dev/rfkill) is not an error here: BlueZ then says what is wrong.
pub fn unblock_bluetooth() {
    let _ = std::process::Command::new("rfkill")
        .args(["unblock", "bluetooth"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Whether a Bluetooth radio is switched off by a key or switch on the computer.
pub fn bluetooth_hard_blocked() -> bool {
    hard_blocked_under(Path::new("/sys/class/rfkill"), "bluetooth")
}

fn hard_blocked_under(dir: &Path, kind: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let read = |f: &str| std::fs::read_to_string(e.path().join(f)).unwrap_or_default();
        read("type").trim() == kind && read("hard").trim() == "1"
    })
}

#[cfg(test)]
mod tests {
    use super::hard_blocked_under;

    fn radio(dir: &std::path::Path, name: &str, kind: &str, hard: &str) {
        let d = dir.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("type"), format!("{kind}\n")).unwrap();
        std::fs::write(d.join("hard"), format!("{hard}\n")).unwrap();
    }

    #[test]
    fn only_a_hard_blocked_bluetooth_radio_counts() {
        let t = tempfile::tempdir().unwrap();
        radio(t.path(), "rfkill0", "wlan", "1");
        radio(t.path(), "rfkill1", "bluetooth", "0");
        assert!(!hard_blocked_under(t.path(), "bluetooth"));
        radio(t.path(), "rfkill2", "bluetooth", "1");
        assert!(hard_blocked_under(t.path(), "bluetooth"));
        assert!(!hard_blocked_under(&t.path().join("missing"), "bluetooth"));
    }
}
