#![cfg(feature = "bus")]
use pikko_music_core::Mix;
use pikko_music_core::music1::{MixSink, Music1Service};
use std::sync::{Arc, Mutex};
use zbus::object_server::Interface;

#[derive(Default)]
struct Rec(Mutex<Vec<Mix>>);
impl MixSink for Rec {
    fn play_mix(&self, m: Mix) -> Result<(), String> {
        self.0.lock().unwrap().push(m);
        Ok(())
    }
}

#[test]
fn play_mix_accepts_only_the_seven_names() {
    let rec = Arc::new(Rec::default());
    let svc = Music1Service::new(rec.clone());
    let call = |s: &str| futures_lite::future::block_on(svc.play_mix(s));
    assert!(call("focus").is_ok());
    assert_eq!(rec.0.lock().unwrap().as_slice(), &[Mix::Focus]);
    for ok in [
        "recently_added",
        "on_repeat",
        "evening",
        "workout",
        "tamil",
        "hindi",
    ] {
        assert!(call(ok).is_ok(), "{ok}");
    }
    let n = rec.0.lock().unwrap().len();
    assert_eq!(n, 7);
    for bad in [
        "focus; rm",
        "",
        "Focus",
        "focus ",
        "focus\n",
        "recently-added",
        "../focus",
    ] {
        assert!(call(bad).is_err(), "{bad:?} must be refused");
    }
    assert_eq!(
        rec.0.lock().unwrap().len(),
        7,
        "a refused name reaches nothing"
    );
}

#[test]
fn a_failing_sink_is_a_dbus_error() {
    struct Fail;
    impl MixSink for Fail {
        fn play_mix(&self, _: Mix) -> Result<(), String> {
            Err("nothing to play".into())
        }
    }
    let svc = Music1Service::new(Arc::new(Fail));
    assert!(futures_lite::future::block_on(svc.play_mix("focus")).is_err());
}

fn squash(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("> <", "><")
}

#[test]
fn introspection_matches_the_interface_file() {
    let svc = Music1Service::new(Arc::new(Rec::default()));
    let mut live = String::new();
    svc.introspect_to_writer(&mut live, 0);
    let file = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data/org.pikkoos.Music1.xml"
    ))
    .unwrap();
    // The file is a whole introspection document; the live text is the
    // interface element. The file must contain exactly that element.
    assert!(
        squash(&file).contains(&squash(&live)),
        "live:\n{live}\nfile:\n{file}"
    );
    assert_eq!(
        squash(&file).matches("<interface ").count(),
        1,
        "one interface in the file"
    );
}
