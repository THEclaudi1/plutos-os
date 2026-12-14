use FirstRunStep::*;
use pikko_signin_core::firstrun::*;

const NO_IMP: Availability = Availability { importer: false };
const IMP: Availability = Availability { importer: true };

fn at(step: FirstRunStep, places: Option<AiPlaces>) -> FirstRunState {
    FirstRunState {
        step,
        places,
        ..FirstRunState::fresh()
    }
}

#[test]
fn fresh_starts_at_where_in_steps() {
    let s = FirstRunState::fresh();
    assert_eq!(
        (s.version, s.phase, s.step),
        (1, FirstRunPhase::Steps, Where)
    );
    assert!(s.overlay_wanted() && !s.tour_wanted());
}

#[test]
fn importer_absent_hides_bring_over() {
    assert!(!steps(&NO_IMP, None).contains(&BringOver));
    assert!(steps(&IMP, None).contains(&BringOver));
}

#[test]
fn device_only_hides_key_and_records_it_skipped() {
    assert!(!steps(&IMP, Some(AiPlaces::DeviceOnly)).contains(&Key));
    let mut s = at(Where, Some(AiPlaces::DeviceOnly));
    s.next(&IMP);
    assert_eq!(s.step, Model);
    assert_eq!(s.skipped, vec![Key]);
}

#[test]
fn step_count_follows_hidden_steps() {
    assert_eq!(steps(&NO_IMP, Some(AiPlaces::DeviceOnly)).len(), 3);
    assert_eq!(steps(&IMP, Some(AiPlaces::DeviceOnly)).len(), 4);
    assert_eq!(steps(&NO_IMP, Some(AiPlaces::DeviceAndCloud)).len(), 4);
    assert_eq!(steps(&IMP, Some(AiPlaces::DeviceAndCloud)).len(), 5);
    assert_eq!(
        steps(&IMP, None),
        steps(&IMP, Some(AiPlaces::DeviceAndCloud))
    );
}

#[test]
fn skip_records_and_advances() {
    let mut s = at(Key, Some(AiPlaces::DeviceAndCloud));
    s.skip(&IMP);
    assert_eq!(s.step, Model);
    assert_eq!(s.skipped, vec![Key]);
}

#[test]
fn back_from_first_stays() {
    let mut s = FirstRunState::fresh();
    s.back(&IMP);
    assert_eq!(s.step, Where);
}

#[test]
fn back_steps_over_hidden_steps() {
    let mut s = at(Model, Some(AiPlaces::DeviceOnly));
    s.back(&IMP);
    assert_eq!(s.step, Where);
    let mut s = at(Privacy, None);
    s.step = Privacy;
    s.back(&IMP);
    assert_eq!(s.step, Model);
}

#[test]
fn next_on_last_step_enters_tour_not_done() {
    let mut s = at(Privacy, Some(AiPlaces::DeviceAndCloud));
    s.next(&NO_IMP);
    assert_eq!(s.phase, FirstRunPhase::Tour);
    assert!(s.tour_wanted() && !s.overlay_wanted());
    let mut s = at(BringOver, None);
    s.next(&IMP);
    assert_eq!(s.phase, FirstRunPhase::Tour);
}

#[test]
fn skip_on_last_step_enters_tour() {
    let mut s = at(BringOver, None);
    s.skip(&IMP);
    assert_eq!(s.phase, FirstRunPhase::Tour);
    assert_eq!(s.skipped, vec![BringOver]);
}

#[test]
fn tour_done_is_the_only_way_to_done() {
    let mut s = FirstRunState::fresh();
    for _ in 0..20 {
        s.next(&IMP);
        s.skip(&IMP);
        s.back(&IMP);
        assert_ne!(s.phase, FirstRunPhase::Done);
    }
    s.tour_done();
    assert_eq!(s.phase, FirstRunPhase::Done);
    assert!(!s.overlay_wanted() && !s.tour_wanted());
}

#[test]
fn tour_phase_survives_json_round_trip() {
    let mut s = at(BringOver, Some(AiPlaces::DeviceAndCloud));
    s.key_saved = true;
    s.cap_usd = Some(5);
    s.location_for_weather = Some(false);
    s.next(&IMP);
    let back = FirstRunState::load(&s.to_json());
    assert_eq!(back, s);
    assert!(back.tour_wanted());
}

#[test]
fn corrupt_json_restarts_in_steps() {
    for bad in ["", "{", "[]", "null", r#"{"version":1,"phase":"Nope"}"#] {
        let s = FirstRunState::load(bad);
        assert_eq!((s.phase, s.step), (FirstRunPhase::Steps, Where), "{bad}");
    }
}

#[test]
fn future_version_is_done() {
    let s = FirstRunState::load(r#"{"version":2,"anything":true}"#);
    assert_eq!(s.phase, FirstRunPhase::Done);
}

#[test]
fn json_has_no_secret_fields() {
    let s = FirstRunState {
        places: Some(AiPlaces::DeviceAndCloud),
        cap_usd: Some(5),
        location_for_weather: Some(true),
        skipped: vec![Key],
        ..FirstRunState::fresh()
    };
    let v: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    let mut want = vec![
        "version",
        "phase",
        "step",
        "places",
        "key_saved",
        "cap_usd",
        "location_for_weather",
        "skipped",
    ];
    want.sort();
    assert_eq!(keys, want);
}
