//! Privacy dots: what `pw-dump` says becomes who is using the camera and the
//! microphone, and the watch says when the bar must change. A fake source
//! plays the readings; nothing here needs PipeWire.
use pikko_shell_core::privacy::{
    FAILURES_ALLOWED, MAX_APP_NAME, MAX_APPS, PrivacySource, PrivacyUse, PrivacyWatch, SOMEONE,
    friendly, parse,
};
use serde_json::json;

/// A source that plays the readings it is given, in order (`None` is a
/// reading that failed), then repeats the last.
struct Fake {
    readings: Vec<Option<String>>,
    next: usize,
}

impl Fake {
    fn new(readings: Vec<Option<String>>) -> Fake {
        Fake { readings, next: 0 }
    }
}

impl PrivacySource for Fake {
    fn read(&mut self) -> Option<String> {
        let i = self.next.min(self.readings.len() - 1);
        self.next += 1;
        self.readings[i].clone()
    }
}

fn node(id: u32, class: &str, state: &str, props: serde_json::Value) -> serde_json::Value {
    let mut p = props;
    p["media.class"] = json!(class);
    json!({ "id": id, "type": "PipeWire:Interface:Node", "info": { "state": state, "props": p } })
}

fn graph(nodes: Vec<serde_json::Value>) -> String {
    serde_json::Value::Array(nodes).to_string()
}

const QUIET: &str = "[]";

#[test]
fn a_running_capture_stream_is_a_microphone_in_use() {
    let g = graph(vec![
        node(
            40,
            "Stream/Input/Audio",
            "running",
            json!({ "application.name": "Firefox" }),
        ),
        node(
            41,
            "Stream/Output/Audio",
            "running",
            json!({ "application.name": "Music" }),
        ),
        node(
            60,
            "Audio/Source",
            "running",
            json!({ "node.name": "alsa_input.pci" }),
        ),
    ]);
    assert_eq!(
        parse(&g),
        PrivacyUse {
            camera: vec![],
            microphone: vec!["Firefox".into()]
        }
    );
}

#[test]
fn a_paused_stream_and_a_level_meter_are_not_in_use() {
    let g = graph(vec![
        node(
            40,
            "Stream/Input/Audio",
            "idle",
            json!({ "application.name": "Firefox" }),
        ),
        node(
            41,
            "Stream/Input/Audio",
            "suspended",
            json!({ "application.name": "Zoom" }),
        ),
        node(
            42,
            "Stream/Input/Audio",
            "running",
            json!({ "application.name": "Volume meter", "stream.monitor": "true" }),
        ),
        node(
            43,
            "Stream/Input/Audio",
            "running",
            json!({ "application.name": "Meter", "stream.monitor": true }),
        ),
    ]);
    assert!(parse(&g).is_idle());
}

#[test]
fn the_plutos_camera_app_is_named_camera() {
    // The portal's remote is this same daemon: its stream is an ordinary node.
    let g = graph(vec![node(
        77,
        "Stream/Input/Video",
        "running",
        json!({ "application.name": "pikko-camera", "pipewire.access.portal.app_id": "" }),
    )]);
    assert_eq!(parse(&g).camera, ["Camera"]);
    let by_id = graph(vec![node(
        78,
        "Stream/Input/Video",
        "running",
        json!({ "application.process.binary": "org.pikkoos.Camera" }),
    )]);
    assert_eq!(parse(&by_id).camera, ["Camera"]);
}

#[test]
fn the_camera_and_the_microphone_are_told_apart() {
    let g = graph(vec![
        node(
            77,
            "Stream/Input/Video",
            "running",
            json!({ "application.name": "Camera" }),
        ),
        node(
            78,
            "Stream/Input/Audio",
            "running",
            json!({ "application.name": "Camera" }),
        ),
        node(
            79,
            "Stream/Input/Audio",
            "running",
            json!({ "application.name": "Meet" }),
        ),
    ]);
    let u = parse(&g);
    assert_eq!(u.camera, ["Camera"]);
    assert_eq!(u.microphone, ["Camera", "Meet"]);
}

#[test]
fn a_camera_open_on_the_device_with_no_app_stream_is_an_app() {
    let g = graph(vec![node(
        30,
        "Video/Source",
        "running",
        json!({ "node.name": "v4l2_input" }),
    )]);
    assert_eq!(parse(&g).camera, [SOMEONE]);
    // An idle camera device is not in use; and a named stream wins over it.
    let idle = graph(vec![node(30, "Video/Source", "idle", json!({}))]);
    assert!(parse(&idle).is_idle());
    let both = graph(vec![
        node(30, "Video/Source", "running", json!({})),
        node(
            77,
            "Stream/Input/Video",
            "running",
            json!({ "application.name": "Cheese" }),
        ),
    ]);
    assert_eq!(parse(&both).camera, ["Cheese"]);
}

#[test]
fn names_are_plain_short_unique_and_never_empty() {
    assert_eq!(friendly("org.pikkoos.Camera"), "Camera");
    assert_eq!(friendly("pikko-camera"), "Camera");
    assert_eq!(friendly("plutos-voice-notes"), "Voice notes");
    assert_eq!(friendly("Firefox"), "Firefox");
    assert_eq!(friendly("org.pikkoos."), "org.pikkoos.");
    assert_eq!(friendly("  \u{202e}Evil\u{0007} \n"), "Evil");
    assert_eq!(friendly("   "), SOMEONE);
    assert!(friendly(&"x".repeat(500)).chars().count() <= MAX_APP_NAME);
    let nodes = (0..20)
        .map(|i| {
            node(
                i,
                "Stream/Input/Audio",
                "running",
                json!({ "application.name": format!("App {i}") }),
            )
        })
        .chain([node(
            99,
            "Stream/Input/Audio",
            "running",
            json!({ "application.name": "App 0" }),
        )])
        .collect();
    assert_eq!(parse(&graph(nodes)).microphone.len(), MAX_APPS);
    // A stream with no name at all is still counted.
    let nameless = graph(vec![node(5, "Stream/Input/Audio", "running", json!({}))]);
    assert_eq!(parse(&nameless).microphone, [SOMEONE]);
}

#[test]
fn unreadable_output_is_idle() {
    for bad in ["", "not json", "{}", "null", "[1, 2]", "[{\"type\": 3}]"] {
        assert!(parse(bad).is_idle(), "{bad:?}");
    }
}

#[test]
fn the_watch_speaks_only_when_something_changes() {
    let mic = graph(vec![node(
        40,
        "Stream/Input/Audio",
        "running",
        json!({ "application.name": "Meet" }),
    )]);
    let cam = graph(vec![
        node(
            40,
            "Stream/Input/Audio",
            "running",
            json!({ "application.name": "Meet" }),
        ),
        node(
            77,
            "Stream/Input/Video",
            "running",
            json!({ "application.name": "pikko-camera" }),
        ),
    ]);
    let mut src = Fake::new(vec![
        Some(QUIET.into()),
        Some(QUIET.into()),
        Some(mic.clone()),
        Some(mic),
        Some(cam),
        Some(QUIET.into()),
    ]);
    let mut w = PrivacyWatch::new();
    // Nothing in use at the start: nothing to say.
    assert_eq!(w.poll(&mut src), None);
    assert_eq!(w.poll(&mut src), None);
    // The microphone goes on.
    let on = w.poll(&mut src).unwrap();
    assert_eq!(on.microphone, ["Meet"]);
    assert!(on.camera.is_empty());
    // The same again: silence.
    assert_eq!(w.poll(&mut src), None);
    // The camera joins it.
    let both = w.poll(&mut src).unwrap();
    assert_eq!(
        (both.camera, both.microphone),
        (vec!["Camera".to_owned()], vec!["Meet".to_owned()])
    );
    // And both stop.
    assert!(w.poll(&mut src).unwrap().is_idle());
    assert!(w.now().is_idle());
}

#[test]
fn a_reading_that_fails_does_not_blink_the_dot() {
    let mic = graph(vec![node(
        40,
        "Stream/Input/Audio",
        "running",
        json!({ "application.name": "Meet" }),
    )]);
    let mut readings = vec![Some(mic)];
    readings.extend((0..=FAILURES_ALLOWED).map(|_| None));
    let mut src = Fake::new(readings);
    let mut w = PrivacyWatch::new();
    assert!(w.poll(&mut src).is_some());
    // Up to the allowed failures, the dot stays.
    for _ in 0..FAILURES_ALLOWED {
        assert_eq!(w.poll(&mut src), None);
        assert_eq!(w.now().microphone, ["Meet"]);
    }
    // One more and nothing can be seen: the dots go.
    assert!(w.poll(&mut src).unwrap().is_idle());
}
