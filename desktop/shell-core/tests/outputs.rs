//! Output profiles (design 9.2.12, part 1): remembered display layouts in
//! `~/.config/pikko/displays.json`, keyed by the set of monitors plugged
//! in; a monitor never seen before extends to the right of the main
//! display and the first-plug card asks what to do with it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use pikko_bridge::{PlugChoice, Side};
use std::time::Duration;

use pikko_shell_core::outputs::{
    Head, HeadConfig, Layout, MAX_SETS, MIRROR_MAX_QUICK, MIRROR_STEADY, MirrorRestarts,
    MirrorWindows, Mode, Plan, Profiles, Screens, Step, WL_MIRROR, WL_MIRROR_APP_ID, WindowMoves,
    connector_order, head_keys, mirror_args, moved_toast, moved_windows, set_key, suggest_scale,
    with_lid,
};
use pikko_shell_core::toplevel::{Toplevel, ToplevelEvent};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pikko-outputs-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn mode(width: u32, height: u32) -> Mode {
    Mode {
        width,
        height,
        refresh_mhz: 60_000,
        preferred: true,
        current: true,
    }
}

/// A 14-inch laptop panel: 1920x1080 on 344 mm.
fn laptop() -> Head {
    Head {
        name: "eDP-1".into(),
        make: "BOE".into(),
        model: "0x0AF1".into(),
        serial: String::new(),
        phys_mm: (344, 194),
        modes: vec![mode(1920, 1080)],
        internal: true,
    }
}

/// A 27-inch 4K monitor: 3840x2160 on 597 mm.
fn monitor() -> Head {
    Head {
        name: "DP-1".into(),
        make: "Dell Inc.".into(),
        model: "DELL U2720Q".into(),
        serial: "ABC123".into(),
        phys_mm: (597, 336),
        modes: vec![mode(3840, 2160)],
        internal: false,
    }
}

fn layout_of(plan: Plan) -> Layout {
    match plan {
        Plan::Apply(l) => l,
        Plan::AskFirstPlug { head, .. } => panic!("asked about {head}"),
    }
}

fn config<'a>(l: &'a Layout, name: &str) -> &'a HeadConfig {
    &l.get(name)
        .unwrap_or_else(|| panic!("{name} in {l:?}"))
        .config
}

#[test]
fn suggested_scale_follows_the_physical_size() {
    // 141 dpi laptop panel.
    assert_eq!(suggest_scale(1920, 344), 1.25);
    // 109 dpi 27-inch QHD.
    assert_eq!(suggest_scale(2560, 597), 1.0);
    // 163 dpi 27-inch 4K.
    assert_eq!(suggest_scale(3840, 597), 1.5);
    // No physical size (projectors, the rig's headless outputs): 1.
    assert_eq!(suggest_scale(1920, 0), 1.0);
    // Clamped to 1..3 whatever the EDID says.
    assert_eq!(suggest_scale(3840, 10), 3.0);
    assert_eq!(suggest_scale(800, 2000), 1.0);
}

#[test]
fn the_key_is_make_model_serial_and_a_set_is_sorted_and_joined() {
    assert_eq!(laptop().key(), "BOE|0x0AF1|");
    assert_eq!(monitor().key(), "Dell Inc.|DELL U2720Q|ABC123");
    assert_eq!(
        set_key(&[monitor(), laptop()]),
        "BOE|0x0AF1|;Dell Inc.|DELL U2720Q|ABC123"
    );
    // Outside text: a separator or a control character in a field can't
    // forge another key.
    let mut odd = monitor();
    odd.model = "A|B;C\u{7}".into();
    assert_eq!(odd.key(), "Dell Inc.|A_B_C|ABC123");
    // Two identical monitors without serials: told apart by plug order
    // (connector name).
    let mut a = monitor();
    a.serial.clear();
    let mut b = a.clone();
    b.name = "DP-2".into();
    let keys = head_keys(&[b.clone(), a.clone()]);
    assert_eq!(
        keys,
        [
            ("DP-1".to_owned(), "Dell Inc.|DELL U2720Q|".to_owned()),
            ("DP-2".to_owned(), "Dell Inc.|DELL U2720Q|#2".to_owned()),
        ]
    );
}

#[test]
fn a_single_unseen_screen_applies_at_its_suggested_scale_without_asking() {
    let p = Profiles::default();
    let l = layout_of(p.plan(&[laptop()]));
    let c = config(&l, "eDP-1");
    assert!(c.enabled && c.main);
    assert_eq!((c.x, c.y, c.scale), (0, 0, 1.25));
    assert_eq!(c.mode, None, "the compositor's mode is kept");
    assert_eq!(l.main(), Some("eDP-1"));
}

#[test]
fn unseen_head_asks_and_defaults_extend_right() {
    let mut p = Profiles::default();
    let alone = layout_of(p.plan(&[laptop()]));
    p.remember(&[laptop()], &alone);

    let heads = [laptop(), monitor()];
    let Plan::AskFirstPlug { head, default } = p.plan(&heads) else {
        panic!("an unseen monitor is asked about");
    };
    assert_eq!(head, "DP-1");
    let lap = config(&default, "eDP-1");
    assert!(lap.enabled && lap.main, "the laptop stays main");
    assert_eq!((lap.x, lap.y, lap.scale), (0, 0, 1.25));
    let mon = config(&default, "DP-1");
    assert!(mon.enabled && !mon.main);
    assert_eq!(mon.mirror_of, None);
    // Right of the laptop's 1920 / 1.25 = 1536 logical pixels.
    assert_eq!((mon.x, mon.y, mon.scale), (1536, 0, 1.5));

    // Plugged in at the first start too: the internal screen is main and
    // the external one is asked about.
    let Plan::AskFirstPlug { head, default } = Profiles::default().plan(&[monitor(), laptop()])
    else {
        panic!("asked");
    };
    assert_eq!(head, "DP-1");
    assert_eq!(default.main(), Some("eDP-1"));
}

#[test]
fn remembered_set_applies_without_asking() {
    let dir = scratch("remember");
    let path = dir.join("config/pikko/displays.json");
    let heads = [laptop(), monitor()];
    let mut p = Profiles::default();
    let Plan::AskFirstPlug { default, .. } = p.plan(&heads) else {
        panic!("asked");
    };
    let chosen = default
        .choose("DP-1", PlugChoice::Extend)
        .unwrap()
        .set_side("DP-1", Side::Left)
        .unwrap();
    p.remember(&heads, &chosen);
    p.save(&path).unwrap();

    let again = Profiles::load(&path);
    assert_eq!(layout_of(again.plan(&heads)), chosen);
    // In any plug order.
    assert_eq!(layout_of(again.plan(&[monitor(), laptop()])), chosen);
    // Each set has its own layout: the laptop alone is still main at 0,0.
    let alone = layout_of(again.plan(&[laptop()]));
    assert_eq!(
        (config(&alone, "eDP-1").x, alone.main()),
        (0, Some("eDP-1"))
    );

    // The file: keyed by the set, then per head, private to the user.
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // (Each set also keeps when it was last used.)
    let set = &json["BOE|0x0AF1|;Dell Inc.|DELL U2720Q|ABC123"]["heads"];
    assert_eq!(
        set["Dell Inc.|DELL U2720Q|ABC123"],
        serde_json::json!({"enabled": true, "x": 0, "y": 0, "scale": 1.5,
            "mode": null, "main": false, "mirror_of": null})
    );
    assert_eq!(set["BOE|0x0AF1|"]["x"], 2560);
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn make_main_moves_flag() {
    let p = Profiles::default();
    let Plan::AskFirstPlug { default, .. } = p.plan(&[laptop(), monitor()]) else {
        panic!("asked");
    };
    let l = default.make_main("DP-1").unwrap();
    assert_eq!(l.main(), Some("DP-1"));
    assert!(!config(&l, "eDP-1").main);
    // Positions stay as they were.
    assert_eq!((config(&l, "DP-1").x, config(&l, "eDP-1").x), (1536, 0));
    // Only a connected, enabled screen can be main.
    assert!(default.make_main("HDMI-A-9").is_none());
    let only = default.choose("DP-1", PlugChoice::OnlyMonitor).unwrap();
    assert!(only.make_main("eDP-1").is_none(), "the laptop is off");
}

#[test]
fn left_right_swap_positions() {
    let p = Profiles::default();
    let Plan::AskFirstPlug { default, .. } = p.plan(&[laptop(), monitor()]) else {
        panic!("asked");
    };
    assert_eq!(default.side("DP-1"), Some(Side::Right));
    let left = default.set_side("DP-1", Side::Left).unwrap();
    // The monitor (3840 / 1.5 = 2560 wide) first, the laptop after it.
    assert_eq!(
        (config(&left, "DP-1").x, config(&left, "eDP-1").x),
        (0, 2560)
    );
    assert_eq!(left.side("DP-1"), Some(Side::Left));
    assert_eq!(left.main(), Some("eDP-1"), "the main display stays main");
    let back = left.set_side("DP-1", Side::Right).unwrap();
    assert_eq!(back, default);
    assert!(default.set_side("HDMI-A-9", Side::Left).is_none());
}

#[test]
fn the_three_first_plug_choices() {
    let p = Profiles::default();
    let Plan::AskFirstPlug { default, .. } = p.plan(&[laptop(), monitor()]) else {
        panic!("asked");
    };
    assert_eq!(default.choose("DP-1", PlugChoice::Extend).unwrap(), default);
    // Mirror: remembered as the main display's copy (shown by wl-mirror,
    // Task 26), placed like an extended screen until then.
    let mirror = default.choose("DP-1", PlugChoice::Mirror).unwrap();
    assert_eq!(
        config(&mirror, "DP-1").mirror_of.as_deref(),
        Some("BOE|0x0AF1|")
    );
    assert_eq!(mirror.main(), Some("eDP-1"));
    // Only the monitor: it is main at 0,0 and the laptop is off.
    let only = default.choose("DP-1", PlugChoice::OnlyMonitor).unwrap();
    let mon = config(&only, "DP-1");
    assert!(mon.enabled && mon.main && (mon.x, mon.y) == (0, 0));
    let lap = config(&only, "eDP-1");
    assert!(!lap.enabled && !lap.main);
    assert!(default.choose("HDMI-A-9", PlugChoice::Extend).is_none());
}

#[test]
fn profiles_file_corrupt_is_ignored_not_fatal() {
    let dir = scratch("corrupt");
    let path = dir.join("pikko/displays.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let heads = [laptop(), monitor()];
    for junk in [
        &b"{not json"[..],
        b"[]",
        b"{\"BOE|0x0AF1|\": 3}",
        b"{\"a\": {\"b\": {\"enabled\": \"yes\"}}}",
        b"",
        &[0xff, 0xfe, 0x00],
    ] {
        fs::write(&path, junk).unwrap();
        let p = Profiles::load(&path);
        assert!(
            matches!(p.plan(&heads), Plan::AskFirstPlug { .. }),
            "{junk:?} is ignored: the monitor is asked about again"
        );
    }
    // A missing file, a folder in its place, a file too big: the same.
    let _ = fs::remove_file(&path);
    assert_eq!(Profiles::load(&path), Profiles::default());
    fs::create_dir(&path).unwrap();
    assert_eq!(Profiles::load(&path), Profiles::default());
    fs::remove_dir(&path).unwrap();
    fs::write(&path, vec![b' '; 2 * 1024 * 1024]).unwrap();
    assert_eq!(Profiles::load(&path), Profiles::default());
    // A remembered layout that can't be right (no screen on, a scale out
    // of range) is not applied: the set is planned as if unseen.
    fs::write(
        &path,
        r#"{"BOE|0x0AF1|": {"BOE|0x0AF1|": {"enabled": false, "x": 0, "y": 0,
            "scale": 1.0, "mode": null, "main": false, "mirror_of": null}},
            "BOE|0x0AF1|;Dell Inc.|DELL U2720Q|ABC123": {
              "BOE|0x0AF1|": {"enabled": true, "x": 0, "y": 0, "scale": 40.0,
                "mode": null, "main": true, "mirror_of": null},
              "Dell Inc.|DELL U2720Q|ABC123": {"enabled": true, "x": 1536, "y": 0,
                "scale": 1.5, "mode": null, "main": false, "mirror_of": null}}}"#,
    )
    .unwrap();
    let p = Profiles::load(&path);
    let alone = layout_of(p.plan(&[laptop()]));
    assert!(config(&alone, "eDP-1").enabled);
    assert!(
        matches!(p.plan(&heads), Plan::Apply(_)),
        "known heads: no card"
    );
    let l = layout_of(p.plan(&heads));
    assert_eq!(config(&l, "eDP-1").scale, 1.25, "the bad scale is not used");
    // Saving over it works.
    let mut p = p;
    p.remember(&[laptop()], &alone);
    p.save(&path).unwrap();
    assert!(Profiles::load(&path) != Profiles::default());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_known_monitor_in_a_new_set_extends_without_asking() {
    let mut p = Profiles::default();
    let pair = [laptop(), monitor()];
    let Plan::AskFirstPlug { default, .. } = p.plan(&pair) else {
        panic!("asked");
    };
    p.remember(&pair, &default);
    // The monitor alone (lid closed at start): seen before, so no card.
    let l = layout_of(p.plan(&[monitor()]));
    assert_eq!(l.main(), Some("DP-1"));
}

#[test]
fn the_screens_follow_plugging_and_answer_the_card() {
    let dir = scratch("screens");
    let path = dir.join("pikko/displays.json");
    let mut s = Screens::load(&path);

    // Start: the laptop alone, remembered at once (nothing to ask).
    let step = s.heads_changed(vec![laptop()]);
    assert_eq!(step.ask, None);
    assert_eq!(step.apply.as_ref().and_then(|l| l.main()), Some("eDP-1"));
    assert_eq!(s.main(), Some("eDP-1"));
    assert!(Profiles::load(&path).plan(&[laptop()]) == Plan::Apply(step.apply.unwrap()));

    // The same set again (a mode or position change): nothing to do.
    assert_eq!(s.heads_changed(vec![laptop()]), Step::default());

    // A monitor: extended right at once, and asked about.
    let step = s.heads_changed(vec![laptop(), monitor()]);
    assert_eq!(step.ask.as_deref(), Some("DP-1"));
    assert_eq!(config(step.apply.as_ref().unwrap(), "DP-1").x, 1536);
    assert_eq!(s.asking(), Some("DP-1"));
    let card = s.card().unwrap();
    assert_eq!(
        (
            card.head.as_str(),
            card.label.as_str(),
            card.side,
            card.main
        ),
        ("DP-1", "DELL U2720Q", Side::Right, false)
    );

    // Extend, then the monitor goes left and becomes main.
    let l = s.choose("DP-1", PlugChoice::Extend).unwrap();
    assert_eq!(config(&l, "DP-1").x, 1536);
    assert_eq!(s.asking(), None, "answered");
    let l = s.set_side("DP-1", Side::Left).unwrap();
    assert_eq!(config(&l, "eDP-1").x, 2560);
    let l = s.make_main("DP-1").unwrap();
    assert_eq!(l.main(), Some("DP-1"));
    assert_eq!(s.main(), Some("DP-1"));
    assert!(s.make_main("HDMI-A-9").is_err());
    assert!(s.choose("HDMI-A-9", PlugChoice::Extend).is_err());

    // Unplugged: the laptop's own layout; plugged again: no card, and the
    // monitor is main on the left again.
    let step = s.heads_changed(vec![laptop()]);
    assert!(!step.close_card);
    assert_eq!(s.main(), Some("eDP-1"));
    let step = s.heads_changed(vec![laptop(), monitor()]);
    assert_eq!(step.ask, None);
    assert_eq!(s.main(), Some("DP-1"));
    assert_eq!(config(step.apply.as_ref().unwrap(), "eDP-1").x, 2560);

    // A second monitor; the card is dismissed (Esc): the default stays and
    // is remembered, so it isn't asked about again.
    let mut other = monitor();
    other.name = "HDMI-A-1".into();
    other.serial = "XYZ".into();
    let three = vec![laptop(), monitor(), other.clone()];
    let step = s.heads_changed(three.clone());
    assert_eq!(step.ask.as_deref(), Some("HDMI-A-1"));
    s.dismiss();
    assert_eq!(s.asking(), None);
    let _ = s.heads_changed(vec![laptop()]);
    assert_eq!(s.heads_changed(three).ask, None);

    // Unplugged while its card shows: the card closes, nothing remembered.
    let mut fourth = monitor();
    fourth.name = "HDMI-A-2".into();
    fourth.serial = "QQQ".into();
    let step = s.heads_changed(vec![laptop(), fourth.clone()]);
    assert_eq!(step.ask.as_deref(), Some("HDMI-A-2"));
    let step = s.heads_changed(vec![laptop()]);
    assert!(step.close_card);
    assert_eq!(s.asking(), None);
    assert_eq!(
        s.heads_changed(vec![laptop(), fourth]).ask.as_deref(),
        Some("HDMI-A-2")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_card_label_is_plain_and_short() {
    let mut h = monitor();
    h.model = "  <b>Big\u{202E}screen</b> with a very long model name that goes on and on ".into();
    let label = h.label();
    assert!(label.chars().count() <= 40, "{label}");
    assert!(!label.contains('\u{202E}'));
    assert!(
        label.starts_with("<b>Big"),
        "shown as text, not markup: {label}"
    );
    let mut bare = monitor();
    bare.make.clear();
    bare.model.clear();
    assert_eq!(bare.label(), "Monitor");
}

// ------------------------------------------------------------ Task 26

fn window(id: u32, outputs: &[&str]) -> Toplevel {
    Toplevel {
        id,
        app_id: "org.example.App".into(),
        title: format!("Window {id}"),
        outputs: outputs.iter().map(|o| (*o).to_owned()).collect(),
        ..Toplevel::default()
    }
}

/// A second monitor, never seen with the first.
fn other_monitor(name: &str, serial: &str) -> Head {
    let mut h = monitor();
    h.name = name.into();
    h.serial = serial.into();
    h
}

#[test]
fn moved_windows_counts_only_sole_output() {
    let windows = [
        window(1, &["DP-1"]),
        window(2, &["DP-1"]),
        // Across both screens: it stays on the laptop's.
        window(3, &["eDP-1", "DP-1"]),
        window(4, &["eDP-1"]),
        // Not on any screen yet (just opened, minimised): not counted.
        window(5, &[]),
    ];
    assert_eq!(moved_windows(&windows, "DP-1"), 2);
    assert_eq!(moved_windows(&windows, "eDP-1"), 1);
    assert_eq!(moved_windows(&windows, "HDMI-A-1"), 0);
    assert_eq!(moved_windows(&[], "DP-1"), 0);
}

#[test]
fn toast_copy_singular_and_plural() {
    assert_eq!(
        moved_toast(1, &laptop()),
        "1 window moved to the laptop screen"
    );
    assert_eq!(
        moved_toast(3, &laptop()),
        "3 windows moved to the laptop screen"
    );
    // Another monitor: by its model, made plain and short.
    assert_eq!(
        moved_toast(2, &monitor()),
        "2 windows moved to the DELL U2720Q"
    );
    let mut odd = monitor();
    odd.model = "<b>Big\u{202E}one</b>".into();
    let copy = moved_toast(1, &odd);
    assert_eq!(copy, "1 window moved to the <b>Bigone</b>");
}

#[test]
fn windows_that_left_a_screen_just_before_it_went_still_count() {
    let mut moves = WindowMoves::default();
    let t0 = std::time::Instant::now();
    // The compositor moved window 1 off DP-1 (its only screen) before the
    // screens' report said DP-1 was gone; window 2 was across both.
    moves.changed(&window(1, &["DP-1"]), &window(1, &[]), t0);
    moves.changed(&window(1, &[]), &window(1, &["eDP-1"]), t0);
    moves.changed(&window(2, &["eDP-1", "DP-1"]), &window(2, &["eDP-1"]), t0);
    let now = [
        window(1, &["eDP-1"]),
        window(2, &["eDP-1"]),
        window(3, &["DP-1"]),
    ];
    let before = moves.before_loss(&now, "DP-1", t0);
    assert_eq!(moved_windows(&before, "DP-1"), 2, "{before:?}");
    // A moment later (a window the user moved by hand), it isn't counted.
    let later = t0 + std::time::Duration::from_secs(2);
    assert_eq!(
        moved_windows(&moves.before_loss(&now, "DP-1", later), "DP-1"),
        1
    );
}

#[test]
fn lid_closed_with_external_disables_internal() {
    let p = Profiles::default();
    let Plan::AskFirstPlug { default, .. } = p.plan(&[laptop(), monitor()]) else {
        panic!("asked");
    };
    let closed = with_lid(&default, true);
    assert!(
        !config(&closed, "eDP-1").enabled,
        "the laptop's screen is off"
    );
    let mon = config(&closed, "DP-1");
    assert!(mon.enabled && mon.main, "the monitor carries on as main");
    assert_eq!((mon.x, mon.y), (0, 0));
    // Opened again: as it was.
    assert_eq!(with_lid(&default, false), default);
    // Mirroring the laptop: the monitor stops mirroring a screen that's off.
    let mirror = default.choose("DP-1", PlugChoice::Mirror).unwrap();
    let closed = with_lid(&mirror, true);
    assert_eq!(config(&closed, "DP-1").mirror_of, None);
    assert!(closed.mirrors().is_empty());
    // No other screen on: closing the lid changes nothing here (the
    // computer sleeps as logind says).
    let alone = layout_of(p.plan(&[laptop()]));
    assert_eq!(with_lid(&alone, true), alone);
    let only = default.choose("DP-1", PlugChoice::OnlyMonitor).unwrap();
    assert_eq!(with_lid(&only, true), only);
}

#[test]
fn the_lid_is_followed_by_the_screens() {
    let dir = scratch("lid");
    let mut s = Screens::load(dir.join("pikko/displays.json"));
    let _ = s.heads_changed(vec![laptop()]);
    assert_eq!(s.set_lid(true), None, "alone: nothing to change");
    let step = s.heads_changed(vec![laptop(), monitor()]);
    // Plugged in with the lid closed: the laptop's screen stays off.
    assert!(!config(step.apply.as_ref().unwrap(), "eDP-1").enabled);
    assert_eq!(s.main(), Some("DP-1"));
    let opened = s.set_lid(false).unwrap();
    assert!(config(&opened, "eDP-1").enabled);
    assert_eq!(s.main(), Some("eDP-1"));
    assert_eq!(s.set_lid(false), None, "no change");
    let closed = s.set_lid(true).unwrap();
    assert!(!config(&closed, "eDP-1").enabled);
    // What is remembered is the layout with the lid open.
    s.dismiss();
    let remembered = Profiles::load(&dir.join("pikko/displays.json"));
    assert!(config(&layout_of(remembered.plan(&[laptop(), monitor()])), "eDP-1").enabled);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mirror_args_reject_unknown_output() {
    let heads = [laptop(), monitor()];
    assert_eq!(
        mirror_args(&heads, "DP-1", "eDP-1"),
        Some(vec![
            WL_MIRROR.to_owned(),
            "--fullscreen-output".to_owned(),
            "DP-1".to_owned(),
            "eDP-1".to_owned(),
        ])
    );
    assert_eq!(WL_MIRROR, "/usr/bin/wl-mirror");
    // Both names must be screens plugged in now, and two different ones.
    assert_eq!(mirror_args(&heads, "HDMI-A-1", "eDP-1"), None);
    assert_eq!(mirror_args(&heads, "DP-1", "HDMI-A-1"), None);
    assert_eq!(mirror_args(&heads, "DP-1", "DP-1"), None);
    assert_eq!(mirror_args(&heads, "", "eDP-1"), None);
    // A name that would read as an option is never passed.
    let mut odd = monitor();
    odd.name = "--help".into();
    assert_eq!(mirror_args(&[laptop(), odd], "--help", "eDP-1"), None);
}

#[test]
fn a_mirrored_monitor_shows_the_main_display() {
    let p = Profiles::default();
    let Plan::AskFirstPlug { default, .. } = p.plan(&[laptop(), monitor()]) else {
        panic!("asked");
    };
    assert!(default.mirrors().is_empty(), "extended: nothing mirrored");
    let mirror = default.choose("DP-1", PlugChoice::Mirror).unwrap();
    assert_eq!(
        mirror.mirrors(),
        vec![("DP-1".to_owned(), "eDP-1".to_owned())]
    );
    assert!(!mirror.extended(), "one screen shown twice isn't extended");
    assert!(default.extended());
    // A mirror whose screen is off shows nothing.
    let only = mirror.choose("DP-1", PlugChoice::OnlyMonitor).unwrap();
    assert!(only.mirrors().is_empty());
}

#[test]
fn present_extends_the_monitor_and_is_never_the_main_display() {
    let p = Profiles::default();
    let Plan::AskFirstPlug { default, .. } = p.plan(&[laptop(), monitor()]) else {
        panic!("asked");
    };
    let mirror = default.choose("DP-1", PlugChoice::Mirror).unwrap();
    let presenting = mirror.present_on("DP-1").unwrap();
    assert_eq!(config(&presenting, "DP-1").mirror_of, None);
    assert!(presenting.extended());
    assert_eq!(presenting.main(), Some("eDP-1"));
    assert!(
        default.present_on("eDP-1").is_none(),
        "not on the main display"
    );
    assert!(default.present_on("HDMI-A-1").is_none());
    // Where the menu bar's item presents: the screen it was chosen on,
    // unless that is the main display; then the first other screen.
    assert_eq!(
        default.present_target(Some("DP-1")).as_deref(),
        Some("DP-1")
    );
    assert_eq!(
        default.present_target(Some("eDP-1")).as_deref(),
        Some("DP-1")
    );
    assert_eq!(default.present_target(None).as_deref(), Some("DP-1"));
    let alone = layout_of(p.plan(&[laptop()]));
    assert_eq!(alone.present_target(None), None);
}

#[test]
fn presenting_ends_when_its_screen_goes() {
    let dir = scratch("present");
    let mut s = Screens::load(dir.join("pikko/displays.json"));
    let _ = s.heads_changed(vec![laptop(), monitor()]);
    s.dismiss();
    assert!(s.mirror_commands().is_empty(), "extended: no wl-mirror");
    let _ = s.choose("DP-1", PlugChoice::Mirror).unwrap();
    assert_eq!(
        s.mirror_commands(),
        vec![vec![
            WL_MIRROR.to_owned(),
            "--fullscreen-output".to_owned(),
            "DP-1".to_owned(),
            "eDP-1".to_owned()
        ]]
    );
    // Not before the compositor says the monitor is on.
    let mut off = monitor();
    off.modes[0].current = false;
    let _ = s.heads_changed(vec![laptop(), off]);
    assert!(s.mirror_commands().is_empty());
    let _ = s.heads_changed(vec![laptop(), monitor()]);
    assert_eq!(s.presenting(), None);
    assert!(s.present_on("eDP-1").is_err());
    assert!(s.present_on("DP-1").is_ok());
    assert_eq!(s.presenting(), Some("DP-1"));
    assert_eq!(
        s.present_choices(),
        vec![("DP-1".to_owned(), "DELL U2720Q".to_owned())]
    );
    s.stop_presenting();
    assert_eq!(s.presenting(), None);
    assert!(s.present_on("DP-1").is_ok());
    let step = s.heads_changed(vec![laptop()]);
    assert_eq!(step.gone, vec!["DP-1".to_owned()]);
    assert_eq!(s.presenting(), None, "its screen went");
    assert!(s.present_choices().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn two_unseen_monitors_are_asked_about_in_turn() {
    let dir = scratch("two-unseen");
    let mut s = Screens::load(dir.join("pikko/displays.json"));
    let _ = s.heads_changed(vec![laptop()]);
    let second = other_monitor("HDMI-A-1", "XYZ");
    let step = s.heads_changed(vec![laptop(), monitor(), second.clone()]);
    assert_eq!(step.ask.as_deref(), Some("DP-1"));
    // Nothing more is asked until the card closes.
    assert_eq!(s.next_card(), None);
    let _ = s.choose("DP-1", PlugChoice::Extend).unwrap();
    assert_eq!(s.next_card().as_deref(), Some("HDMI-A-1"));
    assert_eq!(s.asking(), Some("HDMI-A-1"));
    assert_eq!(s.card().unwrap().head, "HDMI-A-1");
    s.dismiss();
    assert_eq!(s.next_card(), None, "both asked");

    // Two more arrive; the first is answered "only the monitor": the
    // second is off then, so it isn't asked.
    let _ = s.heads_changed(vec![laptop()]);
    let a = other_monitor("DP-2", "AAA");
    let b = other_monitor("DP-3", "BBB");
    let step = s.heads_changed(vec![laptop(), a, b]);
    assert_eq!(step.ask.as_deref(), Some("DP-2"));
    let _ = s.choose("DP-2", PlugChoice::OnlyMonitor).unwrap();
    assert_eq!(s.next_card(), None);

    // Unplugged before its turn: not asked.
    let _ = s.heads_changed(vec![laptop()]);
    let c = other_monitor("DP-4", "CCC");
    let d = other_monitor("DP-5", "DDD");
    let step = s.heads_changed(vec![laptop(), c.clone(), d]);
    assert_eq!(step.ask.as_deref(), Some("DP-4"));
    let step = s.heads_changed(vec![laptop(), c]);
    assert_eq!(step.ask, None, "still asking about DP-4");
    s.dismiss();
    assert_eq!(s.next_card(), None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn past_the_limit_the_least_recently_used_set_goes() {
    let dir = scratch("lru");
    let path = dir.join("pikko/displays.json");
    let mut p = Profiles::default();
    let set_of = |i: usize| vec![laptop(), other_monitor("DP-1", &format!("S{i}"))];
    for i in 0..MAX_SETS {
        let heads = set_of(i);
        let l = match p.plan(&heads) {
            Plan::Apply(l) => l,
            Plan::AskFirstPlug { default, .. } => default,
        };
        assert!(p.remember_at(&heads, &l, 1_000 + i as u64));
    }
    // Set 0 is used again (plugged in): it is the newest now.
    p.used(&set_of(0), 5_000);
    p.save(&path).unwrap();
    let mut p = Profiles::load(&path);
    assert_eq!(p.len(), MAX_SETS);
    let heads = set_of(MAX_SETS);
    let Plan::AskFirstPlug { default, .. } = p.plan(&heads) else {
        panic!("a new monitor is asked about");
    };
    assert!(p.remember_at(&heads, &default, 6_000));
    assert_eq!(p.len(), MAX_SETS);
    // Set 1 (the least recently used) went; set 0 stayed.
    assert!(matches!(p.plan(&set_of(1)), Plan::AskFirstPlug { .. }));
    assert!(matches!(p.plan(&set_of(0)), Plan::Apply(_)));
    assert!(matches!(p.plan(&set_of(2)), Plan::Apply(_)));
    // The file keeps when each set was last used.
    p.save(&path).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let key = set_key(&set_of(0));
    assert_eq!(json[&key]["used"], 5_000);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_file_from_before_last_used_times_still_loads() {
    let dir = scratch("old-format");
    let path = dir.join("pikko/displays.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        r#"{"BOE|0x0AF1|;Dell Inc.|DELL U2720Q|ABC123": {
              "BOE|0x0AF1|": {"enabled": true, "x": 2560, "y": 0, "scale": 1.25,
                "mode": null, "main": false, "mirror_of": null},
              "Dell Inc.|DELL U2720Q|ABC123": {"enabled": true, "x": 0, "y": 0,
                "scale": 1.5, "mode": null, "main": true, "mirror_of": null}}}"#,
    )
    .unwrap();
    let p = Profiles::load(&path);
    let l = layout_of(p.plan(&[laptop(), monitor()]));
    assert_eq!(l.main(), Some("DP-1"));
    assert_eq!(config(&l, "eDP-1").x, 2560);
    let _ = fs::remove_dir_all(&dir);
}

// ------------------------------------------------------ Task 26, round 1

#[test]
fn identical_monitors_are_numbered_in_natural_connector_order() {
    let mut nine = monitor();
    nine.name = "DP-9".into();
    let mut ten = monitor();
    ten.name = "DP-10".into();
    let keys = head_keys(&[ten, nine]);
    assert_eq!(
        keys,
        vec![
            ("DP-9".to_owned(), "Dell Inc.|DELL U2720Q|ABC123".to_owned()),
            (
                "DP-10".to_owned(),
                "Dell Inc.|DELL U2720Q|ABC123#2".to_owned()
            ),
        ]
    );
    let mut names = vec!["HDMI-A-1", "DP-10", "DP-9", "DP-1", "eDP-1"];
    names.sort_by(|a, b| connector_order(a, b));
    assert_eq!(names, ["DP-1", "DP-9", "DP-10", "HDMI-A-1", "eDP-1"]);
}

#[test]
fn closing_the_lid_ends_presenting_on_the_laptop_screen() {
    let dir = scratch("lid-present");
    let mut s = Screens::load(dir.join("pikko/displays.json"));
    let _ = s.heads_changed(vec![laptop(), monitor()]);
    s.dismiss();
    let _ = s.make_main("DP-1").unwrap();
    assert!(
        s.present_on("eDP-1").is_ok(),
        "presenting on the laptop's screen"
    );
    assert_eq!(s.presenting(), Some("eDP-1"));
    let _ = s.set_lid(true).unwrap();
    assert_eq!(
        s.presenting(),
        None,
        "its screen is off with the lid closed"
    );
    // With the lid closed the monitor is the main display: not presentable.
    let _ = s.set_lid(false).unwrap();
    let _ = s.make_main("eDP-1").unwrap();
    let _ = s.set_lid(true);
    assert_eq!(s.main(), Some("DP-1"));
    assert!(s.present_on("DP-1").is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_laptop_screen_is_named_so_in_present_choices() {
    let dir = scratch("present-names");
    let mut s = Screens::load(dir.join("pikko/displays.json"));
    let _ = s.heads_changed(vec![laptop(), monitor()]);
    s.dismiss();
    let _ = s.make_main("DP-1").unwrap();
    assert_eq!(
        s.present_choices(),
        vec![("eDP-1".to_owned(), "the laptop screen".to_owned())]
    );
    let _ = fs::remove_dir_all(&dir);
}

/// With the lid closed the laptop's screen is off: "Present on the laptop
/// screen" isn't offered, and presenting there is refused (it would end at
/// once), so notifications are never held for a screen that is off.
#[test]
fn a_screen_the_lid_turned_off_is_not_presentable() {
    let dir = scratch("lid-choices");
    let mut s = Screens::load(dir.join("pikko/displays.json"));
    let _ = s.heads_changed(vec![laptop(), monitor()]);
    s.dismiss();
    let _ = s.make_main("DP-1").unwrap();
    assert_eq!(s.present_choices().len(), 1, "lid open: the laptop screen");
    let _ = s.set_lid(true).unwrap();
    assert_eq!(s.main(), Some("DP-1"));
    assert_eq!(s.present_choices(), Vec::<(String, String)>::new());
    assert!(s.present_on("eDP-1").is_err());
    assert_eq!(s.presenting(), None);
    // Open again: offered again, and presenting there works.
    let _ = s.set_lid(false);
    assert_eq!(
        s.present_choices(),
        vec![("eDP-1".to_owned(), "the laptop screen".to_owned())]
    );
    assert!(s.present_on("eDP-1").is_ok());
    assert_eq!(s.presenting(), Some("eDP-1"));
    let _ = fs::remove_dir_all(&dir);
}

/// A monitor "Use only the monitor" turned the laptop's screen off: the
/// laptop screen isn't one of the choices while it is off.
#[test]
fn present_choices_list_only_screens_that_are_on() {
    let dir = scratch("present-on-only");
    let mut s = Screens::load(dir.join("pikko/displays.json"));
    let _ = s.heads_changed(vec![laptop(), monitor()]);
    let _ = s.choose("DP-1", PlugChoice::OnlyMonitor).unwrap();
    assert_eq!(s.main(), Some("DP-1"));
    assert_eq!(s.present_choices(), Vec::<(String, String)>::new());
    let _ = fs::remove_dir_all(&dir);
}

fn mirror_window(id: u32) -> Toplevel {
    Toplevel {
        id,
        app_id: WL_MIRROR_APP_ID.into(),
        title: "Wayland Output Mirror for eDP-1".into(),
        outputs: vec!["DP-1".into()],
        ..Toplevel::default()
    }
}

#[test]
fn the_mirror_window_is_not_a_user_window() {
    let mut f = MirrorWindows::default();
    // While the shell mirrors, wl-mirror's window never reaches the list.
    assert_eq!(f.filter(ToplevelEvent::New(mirror_window(7)), true), None);
    assert_eq!(
        f.filter(ToplevelEvent::Changed(mirror_window(7)), false),
        None
    );
    // Its close too (it was never listed).
    assert_eq!(f.filter(ToplevelEvent::Closed(7), false), None);
    // A window that only says so later is taken off the list.
    let mut late = mirror_window(8);
    late.app_id.clear();
    let ev = ToplevelEvent::New(late.clone());
    assert_eq!(f.filter(ev.clone(), true), Some(ev));
    assert_eq!(
        f.filter(ToplevelEvent::Changed(mirror_window(8)), true),
        Some(ToplevelEvent::Closed(8))
    );
    assert_eq!(f.filter(ToplevelEvent::Closed(8), true), None);
    // With no mirror of the shell's running, that app id is an app like any.
    let ev = ToplevelEvent::New(mirror_window(9));
    assert_eq!(f.filter(ev.clone(), false), Some(ev));
    // Other windows pass as they are.
    let ev = ToplevelEvent::New(window(10, &["DP-1"]));
    assert_eq!(f.filter(ev.clone(), true), Some(ev));
    let ev = ToplevelEvent::Closed(10);
    assert_eq!(f.filter(ev.clone(), true), Some(ev));
    // And so the toast counts nothing on a mirroring screen.
    let listed: Vec<Toplevel> = Vec::new();
    assert_eq!(moved_windows(&listed, "DP-1"), 0);
}

#[test]
fn a_mirror_that_stops_is_started_again_with_a_backoff_and_a_cap() {
    let mut r = MirrorRestarts::default();
    let quick = Duration::from_millis(200);
    let mut delays = Vec::new();
    while let Some(d) = r.exited(quick) {
        delays.push(d);
        assert!(delays.len() <= MIRROR_MAX_QUICK as usize, "{delays:?}");
    }
    assert_eq!(delays.len(), MIRROR_MAX_QUICK as usize);
    assert_eq!(delays[0], Duration::from_millis(500), "promptly at first");
    assert!(delays.windows(2).all(|w| w[1] >= w[0]), "{delays:?}");
    assert!(delays.iter().all(|d| *d <= Duration::from_secs(8)));
    // Given up: no more restarts until it is wanted afresh.
    assert_eq!(r.exited(quick), None);
    r.reset();
    assert_eq!(r.exited(quick), Some(Duration::from_millis(500)));
    // One that ran a good while starts again promptly.
    let _ = r.exited(quick);
    assert_eq!(r.exited(MIRROR_STEADY), Some(Duration::from_millis(500)));
}

/// A refused "Present on" changes nothing: with three screens, presenting
/// on one, the lid closed and the laptop's screen mirroring the main
/// display, "Present on the laptop screen" (off with the lid closed) is
/// refused before anything is set up or remembered, and the screen
/// presented on before stays presented on (its hold stays right).
#[test]
fn a_refused_present_changes_nothing() {
    let dir = scratch("present-refused");
    let path = dir.join("pikko/displays.json");
    let mut s = Screens::load(&path);
    let _ = s.heads_changed(vec![laptop(), monitor(), other_monitor("HDMI-A-1", "XYZ")]);
    s.dismiss();
    while s.next_card().is_some() {
        s.dismiss();
    }
    let _ = s.make_main("DP-1").unwrap();
    let _ = s.choose("eDP-1", PlugChoice::Mirror).unwrap();
    assert!(s.present_on("HDMI-A-1").is_ok());
    assert_eq!(s.presenting(), Some("HDMI-A-1"));
    let _ = s.set_lid(true);
    assert_eq!(
        s.presenting(),
        Some("HDMI-A-1"),
        "still on with the lid closed"
    );
    let saved = fs::read(&path).unwrap();
    let layout = s.layout().cloned();

    assert!(s.present_on("eDP-1").is_err(), "off with the lid closed");
    assert_eq!(
        s.presenting(),
        Some("HDMI-A-1"),
        "the earlier presenting stays"
    );
    assert_eq!(s.layout().cloned(), layout, "nothing set up");
    assert_eq!(fs::read(&path).unwrap(), saved, "nothing remembered");
    let _ = fs::remove_dir_all(&dir);
}
