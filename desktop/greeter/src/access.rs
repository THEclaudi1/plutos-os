//! The greeter's own accessibility switches. They apply to the greeter only;
//! the person's own settings apply after sign-in.
//!
//! - Bigger text: the greeter's own GSettings `text-scaling-factor` 1.25
//!   (when the schema is installed) and the page's `Event::A11y` text scale.
//! - High contrast: `Event::A11y`.
//! - Screen reader: starts or stops `/usr/bin/orca` with a fixed argv (none).
//!   When it is not installed the switch says so.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use gtk4::gio;
use gtk4::prelude::*;

/// What the switch says when there is no screen reader.
pub const ORCA_MISSING: &str = "Screen reader isn't installed";

const ORCA: &str = "/usr/bin/orca";
/// The text scale "Bigger text" asks for.
pub const BIGGER: f64 = 1.25;

/// The screen reader's program. Test builds may name a stub.
pub fn orca_path() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(p) = std::env::var_os("PIKKO_GREETER_ORCA").filter(|v| !v.is_empty()) {
        return p.into();
    }
    PathBuf::from(ORCA)
}

/// The running screen reader, if any. Stopped when this is dropped.
pub struct Orca {
    path: PathBuf,
    child: Option<Child>,
}

impl Orca {
    pub fn new(path: &Path) -> Orca {
        Orca {
            path: path.to_path_buf(),
            child: None,
        }
    }

    /// Whether it is running now (one that ended by itself is not).
    pub fn running(&mut self) -> bool {
        if let Some(c) = self.child.as_mut()
            && !matches!(c.try_wait(), Ok(None))
        {
            self.child = None;
        }
        self.child.is_some()
    }

    /// Starts or stops it. No arguments, no added environment, no input.
    pub fn set(&mut self, on: bool) -> Result<(), &'static str> {
        if !on {
            self.stop();
            return Ok(());
        }
        if self.running() {
            return Ok(());
        }
        if !self.path.is_file() {
            return Err(ORCA_MISSING);
        }
        let child = Command::new(&self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ORCA_MISSING)?;
        self.child = Some(child);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for Orca {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Writes the greeter's own `text-scaling-factor` (1.25 or back to 1.0).
/// Nothing happens where the schema is not installed.
pub fn apply_text_scale(bigger: bool) {
    let Some(source) = gio::SettingsSchemaSource::default() else {
        return;
    };
    if source.lookup("org.gnome.desktop.interface", true).is_none() {
        return;
    }
    let settings = gio::Settings::new("org.gnome.desktop.interface");
    if let Err(e) = settings.set_double("text-scaling-factor", if bigger { BIGGER } else { 1.0 }) {
        eprintln!("pikko-greeter: text size not saved: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("pikko-greeter-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn missing_orca_is_reported() {
        let mut o = Orca::new(Path::new("/nonexistent/orca"));
        assert_eq!(o.set(true), Err(ORCA_MISSING));
        assert!(!o.running());
        assert_eq!(o.set(false), Ok(()));
    }

    #[test]
    fn orca_starts_with_no_arguments_and_stops() {
        let d = temp("orca");
        let log = d.join("argc");
        let stub = d.join("orca");
        fs::write(
            &stub,
            format!(
                "#!/bin/sh\necho \"argc=$#\" >> {}\nexec sleep 30\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
        let mut o = Orca::new(&stub);
        o.set(true).unwrap();
        assert!(o.running());
        let end = Instant::now() + Duration::from_secs(5);
        while !log.exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(fs::read_to_string(&log).unwrap().trim(), "argc=0");
        o.set(false).unwrap();
        assert!(!o.running());
    }
}
