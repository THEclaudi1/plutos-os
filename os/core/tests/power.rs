use pikko_os_core::*;
use std::fs;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pikko-power-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn supply(root: &Path, name: &str, kv: &[(&str, &str)]) {
    let d = root.join("sys/class/power_supply").join(name);
    fs::create_dir_all(&d).unwrap();
    for (k, v) in kv {
        fs::write(d.join(k), format!("{v}\n")).unwrap();
    }
}

#[test]
fn rule_table() {
    let p = |has, ac, pct| PowerFacts {
        has_battery: has,
        on_ac: ac,
        battery_percent: pct,
    };
    assert!(power_ok(&p(false, false, None)));
    assert!(power_ok(&p(true, true, Some(5))));
    assert!(power_ok(&p(true, false, Some(51))));
    assert!(!power_ok(&p(true, false, Some(50))));
    assert!(!power_ok(&p(true, false, Some(49))));
    assert!(!power_ok(&p(true, false, None)));
    assert!(on_power(&p(false, false, None)));
    assert!(on_power(&p(true, true, Some(1))));
    assert!(!on_power(&p(true, false, Some(99))));
}

#[test]
fn reads_laptop_tree() {
    let r = scratch("laptop");
    supply(
        &r,
        "BAT0",
        &[("type", "Battery"), ("capacity", "42"), ("scope", "System")],
    );
    supply(&r, "AC", &[("type", "Mains"), ("online", "0")]);
    let f = power_facts_from(&r);
    assert_eq!(
        f,
        PowerFacts {
            has_battery: true,
            on_ac: false,
            battery_percent: Some(42)
        }
    );
    supply(&r, "AC", &[("type", "Mains"), ("online", "1")]);
    assert!(power_facts_from(&r).on_ac);
}

#[test]
fn no_directory_means_no_battery() {
    let r = scratch("none");
    let f = power_facts_from(&r);
    assert!(!f.has_battery);
    assert!(power_ok(&f) && on_power(&f));
}

#[test]
fn device_scope_battery_is_ignored() {
    let r = scratch("mouse");
    supply(
        &r,
        "hid-mouse",
        &[("type", "Battery"), ("capacity", "10"), ("scope", "Device")],
    );
    let f = power_facts_from(&r);
    assert!(!f.has_battery);
    assert!(power_ok(&f));
}
