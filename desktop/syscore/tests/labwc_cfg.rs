use pikko_syscore::labwc_cfg::*;
use pikko_syscore::shortcuts::*;
use std::fs;

const BASE: &str = r#"<?xml version="1.0"?>
<labwc_config>
  <keyboard>
    <keybind key="W-l"><action name="Execute" command="/usr/bin/pikko-shellctl lock" /></keybind>
    <keybind key="A-F4"><action name="Close" /></keybind>
  </keyboard>
</labwc_config>
"#;

fn doc(s: &str) -> roxmltree::Document<'_> {
    roxmltree::Document::parse(s).expect("well-formed xml")
}

fn keybinds<'a>(d: &'a roxmltree::Document<'a>) -> Vec<roxmltree::Node<'a, 'a>> {
    d.descendants()
        .filter(|n| n.has_tag_name("keybind"))
        .collect()
}

fn child_text(d: &roxmltree::Document<'_>, path: &[&str]) -> Option<String> {
    let mut cur = d.root_element();
    for p in path {
        cur = cur.children().find(|n| n.has_tag_name(*p))?;
    }
    Some(cur.text().unwrap_or("").trim().to_string())
}

#[test]
fn remap_replaces_default_keybind_only() {
    let mut b = Bindings::default();
    b.set(ShortcutId::Lock, "W-F1").unwrap();
    let out = apply_shortcuts(BASE, &b).unwrap();
    let d = doc(&out);
    let kb = keybinds(&d);
    assert!(kb.iter().all(|k| k.attribute("key") != Some("W-l")));
    let f1 = kb
        .iter()
        .find(|k| k.attribute("key") == Some("W-F1"))
        .unwrap();
    let a = f1.children().find(|n| n.has_tag_name("action")).unwrap();
    assert_eq!(a.attribute("name"), Some("Execute"));
    assert_eq!(a.attribute("command"), Some("/usr/bin/pikko-shellctl lock"));
    let f4 = kb
        .iter()
        .find(|k| k.attribute("key") == Some("A-F4"))
        .unwrap();
    assert!(f4.children().any(|n| n.attribute("name") == Some("Close")));
    assert_eq!(kb.len(), 2);
}

#[test]
fn remap_labwc_action_with_attribute() {
    let base = r#"<labwc_config><keyboard>
<keybind key="W-Left"><action name="SnapToEdge" direction="left" /></keybind>
</keyboard></labwc_config>"#;
    let mut b = Bindings::default();
    b.set(ShortcutId::SnapLeft, "C-A-Left").unwrap();
    let out = apply_shortcuts(base, &b).unwrap();
    let d = doc(&out);
    let kb = keybinds(&d);
    assert_eq!(kb.len(), 1);
    assert_eq!(kb[0].attribute("key"), Some("C-A-Left"));
    let a = kb[0].children().find(|n| n.has_tag_name("action")).unwrap();
    assert_eq!(a.attribute("name"), Some("SnapToEdge"));
    assert_eq!(a.attribute("direction"), Some("left"));
}

#[test]
fn unchanged_bindings_leave_rc_identical() {
    assert_eq!(apply_shortcuts(BASE, &Bindings::default()).unwrap(), BASE);
}

#[test]
fn remap_creates_keyboard_section_when_missing() {
    let mut b = Bindings::default();
    b.set(ShortcutId::Lock, "W-F1").unwrap();
    let out = apply_shortcuts("<labwc_config></labwc_config>", &b).unwrap();
    assert_eq!(keybinds(&doc(&out)).len(), 1);
}

#[test]
fn malformed_base_is_an_error() {
    assert!(apply_shortcuts("<labwc_config>", &Bindings::default()).is_err());
}

#[test]
fn libinput_touchpad_pointer_speed() {
    let l = LibinputPrefs {
        touchpad: DevicePrefs {
            pointer_speed: Some(0.4),
            natural_scroll: Some(true),
            tap: Some(false),
            left_handed: Some(true),
            accel_profile: Some(AccelProfile::Flat),
            disable_while_typing: Some(true),
            click_method: Some(ClickMethod::Clickfinger),
        },
        ..Default::default()
    };
    let out = apply_libinput("<labwc_config></labwc_config>", &l);
    let d = doc(&out);
    let dev = d
        .descendants()
        .find(|n| n.has_tag_name("device") && n.attribute("category") == Some("touchpad"))
        .unwrap();
    let t = |name: &str| {
        dev.children()
            .find(|n| n.has_tag_name(name))
            .unwrap()
            .text()
            .unwrap()
            .to_string()
    };
    assert_eq!(t("pointerSpeed"), "0.4");
    assert_eq!(t("naturalScroll"), "yes");
    assert_eq!(t("tap"), "no");
    assert_eq!(t("leftHanded"), "yes");
    assert_eq!(t("accelProfile"), "flat");
    assert_eq!(t("disableWhileTyping"), "yes");
    assert_eq!(t("clickMethod"), "clickfinger");
    // Untouched category is not written.
    assert!(!out.contains("non-touch"));
}

#[test]
fn libinput_mouse_uses_non_touch_and_keeps_base_settings() {
    let base = r#"<labwc_config><libinput><device category="touchpad"><tap>yes</tap><naturalScroll>yes</naturalScroll></device></libinput></labwc_config>"#;
    let l = LibinputPrefs {
        touchpad: DevicePrefs {
            natural_scroll: Some(false),
            ..Default::default()
        },
        mouse: DevicePrefs {
            pointer_speed: Some(-0.25),
            ..Default::default()
        },
    };
    let out = apply_libinput(base, &l);
    let d = doc(&out);
    let devs: Vec<_> = d
        .descendants()
        .filter(|n| n.has_tag_name("device"))
        .collect();
    assert_eq!(devs.len(), 2);
    let tp = devs
        .iter()
        .find(|n| n.attribute("category") == Some("touchpad"))
        .unwrap();
    let get = |n: &roxmltree::Node, name: &str| {
        n.children()
            .find(|c| c.has_tag_name(name))
            .and_then(|c| c.text())
            .map(str::to_string)
    };
    assert_eq!(get(tp, "tap").as_deref(), Some("yes"));
    assert_eq!(get(tp, "naturalScroll").as_deref(), Some("no"));
    let m = devs
        .iter()
        .find(|n| n.attribute("category") == Some("non-touch"))
        .unwrap();
    assert_eq!(get(m, "pointerSpeed").as_deref(), Some("-0.25"));
}

#[test]
fn magnifier_init_scale_written() {
    let out = apply_magnifier("<labwc_config></labwc_config>", 2.5);
    assert_eq!(
        child_text(&doc(&out), &["magnifier", "initScale"]).as_deref(),
        Some("2.5")
    );
    let again = apply_magnifier(&out, 4.0);
    assert_eq!(
        child_text(&doc(&again), &["magnifier", "initScale"]).as_deref(),
        Some("4")
    );
    assert_eq!(again.matches("initScale").count(), 2);
}

#[test]
fn environment_lines_exact() {
    assert_eq!(
        environment(32, "Yaru"),
        "XCURSOR_SIZE=32\nXCURSOR_THEME=Yaru\n"
    );
}

#[test]
fn environment_refuses_to_smuggle_lines() {
    let e = environment(24, "Yaru\nLD_PRELOAD=/x");
    assert_eq!(e.lines().count(), 2);
    assert!(e.ends_with("XCURSOR_THEME=YaruLD_PRELOADx\n"));
}

#[test]
fn sticky_keys_element_written() {
    let out = apply_sticky(BASE, true);
    assert_eq!(
        child_text(&doc(&out), &["keyboard", "stickyKeys"]).as_deref(),
        Some("yes")
    );
    let out = apply_sticky(&out, false);
    assert_eq!(
        child_text(&doc(&out), &["keyboard", "stickyKeys"]).as_deref(),
        Some("no")
    );
    assert_eq!(keybinds(&doc(&out)).len(), 2);
}

#[test]
fn animations_element_written() {
    // The base has no <theme>: it is added, then changed in place.
    let out = apply_animations(BASE, false);
    assert_eq!(
        child_text(&doc(&out), &["theme", "animations"]).as_deref(),
        Some("no")
    );
    let out = apply_animations(&out, true);
    assert_eq!(
        child_text(&doc(&out), &["theme", "animations"]).as_deref(),
        Some("yes")
    );
    assert_eq!(keybinds(&doc(&out)).len(), 2);
    // A theme with other settings keeps them.
    let themed = "<labwc_config><theme><name>Pikko</name></theme></labwc_config>";
    let out = apply_animations(themed, false);
    assert_eq!(
        child_text(&doc(&out), &["theme", "name"]).as_deref(),
        Some("Pikko")
    );
    assert_eq!(
        child_text(&doc(&out), &["theme", "animations"]).as_deref(),
        Some("no")
    );
}

struct Dirs {
    _t: tempfile::TempDir,
    pkg: std::path::PathBuf,
    user: std::path::PathBuf,
    out: std::path::PathBuf,
}

fn dirs() -> Dirs {
    let t = tempfile::tempdir().unwrap();
    let pkg = t.path().join("pkg");
    let user = t.path().join("user");
    let out = t.path().join("run/pikko/labwc");
    fs::create_dir_all(&pkg).unwrap();
    fs::create_dir_all(&user).unwrap();
    fs::write(pkg.join("rc.xml"), BASE).unwrap();
    fs::write(pkg.join("menu.xml"), "<openbox_menu/>").unwrap();
    fs::write(
        pkg.join("environment"),
        "# c\nXCURSOR_THEME=Old\nXCURSOR_SIZE=1\nFOO=bar\n",
    )
    .unwrap();
    Dirs {
        _t: t,
        pkg,
        user,
        out,
    }
}

fn tree_snapshot(p: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<_> = fs::read_dir(p)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    v.sort();
    v
}

fn compose(d: &Dirs, b: &Bindings) -> std::io::Result<()> {
    compose_dir(
        &d.pkg,
        &d.user,
        &d.out,
        b,
        &LibinputPrefs::default(),
        2.0,
        (32, "Yaru"),
        true,
        true,
    )
}

#[test]
fn compose_dir_merges_package_and_user_files_and_leaves_pkg_untouched() {
    let d = dirs();
    fs::write(d.user.join("shortcuts.json"), r#"{"Lock":"W-F1"}"#).unwrap();
    fs::write(
        d.user.join("rc.override.xml"),
        r#"<labwc_config><libinput><device category="touchpad"><tap>no</tap></device></libinput></labwc_config>"#,
    )
    .unwrap();
    let before = tree_snapshot(&d.pkg);
    compose(&d, &Bindings::default()).unwrap();
    assert_eq!(tree_snapshot(&d.pkg), before);
    let rc = fs::read_to_string(d.out.join("rc.xml")).unwrap();
    let x = doc(&rc);
    let keys: Vec<_> = keybinds(&x)
        .iter()
        .map(|k| k.attribute("key").unwrap().to_string())
        .collect();
    assert!(keys.contains(&"W-F1".to_string()));
    assert!(!keys.contains(&"W-l".to_string()));
    assert_eq!(
        child_text(&x, &["magnifier", "initScale"]).as_deref(),
        Some("2")
    );
    assert_eq!(
        child_text(&x, &["keyboard", "stickyKeys"]).as_deref(),
        Some("yes")
    );
    // The compose helper passes animations on.
    assert_eq!(
        child_text(&x, &["theme", "animations"]).as_deref(),
        Some("yes")
    );
    assert!(rc.contains("<tap>no</tap>"));
    assert_eq!(
        fs::read_to_string(d.out.join("menu.xml")).unwrap(),
        "<openbox_menu/>"
    );
    let env = fs::read_to_string(d.out.join("environment")).unwrap();
    assert!(env.contains("FOO=bar"));
    assert!(env.contains("XCURSOR_SIZE=32\n"));
    assert!(env.contains("XCURSOR_THEME=Yaru\n"));
    assert!(!env.contains("XCURSOR_THEME=Old"));
    assert!(!env.contains("XCURSOR_SIZE=1\n"));
    // No temp leftovers beside the output directory.
    let siblings: Vec<_> = fs::read_dir(d.out.parent().unwrap()).unwrap().collect();
    assert_eq!(siblings.len(), 1);
}

#[test]
fn compose_dir_replaces_an_existing_output() {
    let d = dirs();
    compose(&d, &Bindings::default()).unwrap();
    fs::write(d.out.join("stale"), "x").unwrap();
    compose(&d, &Bindings::default()).unwrap();
    assert!(!d.out.join("stale").exists());
    assert!(d.out.join("rc.xml").exists());
}

#[test]
fn compose_dir_drops_foreign_elements_from_user_override() {
    let d = dirs();
    fs::write(
        d.user.join("rc.override.xml"),
        r#"<labwc_config>
  <core><gap>99</gap></core>
  <windowRules><windowRule identifier="x"><action name="Execute" command="/bin/sh" /></windowRule></windowRules>
  <magnifier><initScale>3</initScale></magnifier>
  <keyboard>
    <keybind key="W-F5"><action name="Close" /></keybind>
    <keybind key="W-F6"><action name="Execute" command="/bin/sh -c evil" /></keybind>
    <default />
  </keyboard>
  <keybind key="W-F7"><action name="Iconify" /></keybind>
</labwc_config>"#,
    )
    .unwrap();
    compose(&d, &Bindings::default()).unwrap();
    let rc = fs::read_to_string(d.out.join("rc.xml")).unwrap();
    assert!(!rc.contains("<core"));
    assert!(!rc.contains("windowRule"));
    assert!(!rc.contains("99"));
    assert!(!rc.contains("evil"));
    assert!(!rc.contains("<default"));
    let x = doc(&rc);
    // The override is applied last, so its magnifier wins over the argument.
    assert_eq!(
        child_text(&x, &["magnifier", "initScale"]).as_deref(),
        Some("3")
    );
    let keys: Vec<_> = keybinds(&x)
        .iter()
        .map(|k| k.attribute("key").unwrap().to_string())
        .collect();
    assert!(keys.contains(&"W-F5".to_string()));
    assert!(keys.contains(&"W-F7".to_string()));
    assert!(!keys.contains(&"W-F6".to_string()));
}

#[test]
fn compose_dir_with_corrupt_shortcuts_json_uses_defaults() {
    let d = dirs();
    fs::write(d.user.join("shortcuts.json"), "{ nope").unwrap();
    compose(&d, &Bindings::default()).unwrap();
    let rc = fs::read_to_string(d.out.join("rc.xml")).unwrap();
    assert!(
        doc(&rc)
            .descendants()
            .any(|n| n.attribute("key") == Some("W-l"))
    );
}

#[test]
fn compose_dir_with_corrupt_override_xml_ignores_it() {
    let d = dirs();
    fs::write(d.user.join("rc.override.xml"), "<labwc_config><oops>").unwrap();
    compose(&d, &Bindings::default()).unwrap();
    assert!(d.out.join("rc.xml").exists());
}

#[test]
fn compose_dir_never_writes_into_the_package_dir() {
    let d = dirs();
    let inside = d.pkg.join("out");
    let r = compose_dir(
        &d.pkg,
        &d.user,
        &inside,
        &Bindings::default(),
        &LibinputPrefs::default(),
        2.0,
        (24, "Yaru"),
        false,
        true,
    );
    assert!(r.is_err());
    assert!(!inside.exists());
    let r = compose_dir(
        &d.pkg,
        &d.user,
        &d.pkg,
        &Bindings::default(),
        &LibinputPrefs::default(),
        2.0,
        (24, "Yaru"),
        false,
        true,
    );
    assert!(r.is_err());
}

#[test]
fn compose_dir_missing_package_file_is_an_error_and_writes_nothing() {
    let d = dirs();
    fs::remove_file(d.pkg.join("menu.xml")).unwrap();
    assert!(compose(&d, &Bindings::default()).is_err());
    assert!(!d.out.exists());
}

#[test]
fn compose_dir_uses_passed_bindings_when_no_user_file() {
    let d = dirs();
    let mut b = Bindings::default();
    b.set(ShortcutId::Lock, "W-F2").unwrap();
    compose(&d, &b).unwrap();
    let rc = fs::read_to_string(d.out.join("rc.xml")).unwrap();
    assert!(rc.contains("W-F2"));
}

#[test]
fn real_package_rc_xml_survives_remapping_every_id() {
    let rc = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../session/data/labwc/rc.xml"
    ))
    .unwrap();
    let mut b = Bindings::default();
    for (i, id) in ShortcutId::ALL.into_iter().enumerate() {
        b.set(id, &format!("C-A-F{}", i + 1)).unwrap();
    }
    let out = apply_shortcuts(&rc, &b).unwrap();
    let out = apply_sticky(
        &apply_magnifier(&apply_libinput(&out, &LibinputPrefs::default()), 3.0),
        true,
    );
    let d = doc(&out);
    assert!(out.contains("Plutos (preview)") || out.contains("labwc configuration"));
    assert!(
        keybinds(&d)
            .iter()
            .any(|k| k.attribute("key") == Some("Super_L"))
    );
}
