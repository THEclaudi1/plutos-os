use std::sync::Arc;

use pikko_agent::model::SpendTracker;
use pikko_agent::spend_log::CloudLog;

#[test]
fn log_keeps_200_newest() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cloud-log.json");
    let mut log = CloudLog::load(&file);
    for i in 0..205u64 {
        log.record(i, "m", 0.01);
    }
    assert_eq!(log.items().len(), 200);
    // Newest first; the 5 oldest are gone.
    assert_eq!(log.items()[0].at_unix, 204);
    assert_eq!(log.items().last().unwrap().at_unix, 5);
    let again = CloudLog::load(&file);
    assert_eq!(again.items(), log.items(), "survives a restart");
}

#[test]
fn log_holds_no_prompt_text() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cloud-log.json");
    let mut log = CloudLog::load(&file);
    log.record(1, "openrouter/auto", 0.002);
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let rows = v.as_array().expect("a list of rows");
    assert_eq!(rows.len(), 1);
    let mut keys: Vec<&str> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    keys.sort();
    assert_eq!(keys, ["at_unix", "cost_usd", "model"]);
}

#[test]
fn log_cleans_the_model_name_and_survives_a_corrupt_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cloud-log.json");
    std::fs::write(&file, "garbage").unwrap();
    let mut log = CloudLog::load(&file);
    assert!(log.items().is_empty());
    log.record(1, "m\u{1b}[31m\nx", -3.0);
    let item = &log.items()[0];
    assert!(!item.model.contains('\u{1b}') && !item.model.contains('\n'));
    assert!(item.cost_usd >= 0.0);
}

#[test]
fn set_cap_takes_effect_for_next_reservation() {
    let t = Arc::new(SpendTracker::new(1.0));
    assert!(t.reserve(2.0).is_none());
    t.set_cap(5.0);
    let r = t.reserve(2.0).expect("room after the cap was raised");
    r.cancel();
    t.record(0.5);
    let (spent, cap) = t.snapshot();
    assert!((spent - 0.5).abs() < 1e-9);
    assert_eq!(cap, 5.0);
    t.set_cap(0.25);
    assert!(
        t.reserve(0.01).is_none(),
        "lowering the cap stops new requests"
    );
}
