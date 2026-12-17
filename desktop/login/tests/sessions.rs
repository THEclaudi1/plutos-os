#![cfg(target_os = "linux")]
mod common;

use common::*;
use pikko_login::sessions::{LiveSession, live, live_uids, session_of};
use zbus::Variant;

fn s(id: &str, uid: u32, class: &str, seat: Option<&str>, active: bool) -> LiveSession {
    LiveSession {
        id: id.into(),
        uid,
        name: format!("u{uid}"),
        class: class.into(),
        seat: seat.map(String::from),
        active,
    }
}

#[test]
fn live_uids_only_user_class_on_seat0() {
    let all = [
        s("1", 1000, "user", Some("seat0"), true),
        s("2", 1001, "greeter", Some("seat0"), true),
        s("3", 1002, "user", None, false),
        s("4", 1003, "user", Some("seat1"), false),
        s("5", 1000, "user", Some("seat0"), false),
        s("6", 1004, "user", Some("seat0"), false),
    ];
    assert_eq!(live_uids(&all), vec![1000, 1004]);
    assert_eq!(live_uids(&[]), Vec::<u32>::new());
}

#[test]
fn session_of_finds_the_live_session() {
    let all = [
        s("5", 1000, "user", Some("seat0"), false),
        s("1", 1000, "user", Some("seat0"), true),
        s("2", 1001, "greeter", Some("seat0"), true),
    ];
    assert_eq!(session_of(&all, 1000).unwrap().id, "1");
    assert!(session_of(&all, 1001).is_none());
    assert!(session_of(&all, 9).is_none());
}

#[test]
fn live_reads_the_mock_sessions() {
    block_on(async {
        let c = system().await;
        add_session(&c, "51", "seat0", 3000, "greeterish").await;
        set_prop(&c, "51", "Class", Variant::from("greeter")).await;
        add_session(&c, "52", "seat0", 3001, "gone").await;
        set_prop(&c, "52", "State", Variant::from("closing")).await;
        let all = live(&c).await.unwrap();
        let rig = all.iter().find(|x| x.id == "3").expect("rig session");
        assert_eq!(
            (rig.uid, rig.name.as_str(), rig.class.as_str()),
            (1000, "ubuntu", "user")
        );
        assert_eq!(rig.seat.as_deref(), Some("seat0"));
        assert!(rig.active);
        assert_eq!(all.iter().find(|x| x.id == "51").unwrap().class, "greeter");
        assert!(
            all.iter().all(|x| x.id != "52"),
            "closing sessions are left out"
        );
        let uids = live_uids(&all);
        assert!(uids.contains(&1000) && !uids.contains(&3000) && !uids.contains(&3001));
    });
}
