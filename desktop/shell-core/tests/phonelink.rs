//! The phone link's local control socket, as Settings and the menu bar use it,
//! and the three small files that configure it. A fake service answers on a
//! real Unix socket; nothing here needs the link.
use std::path::PathBuf;

use pikko_shell_core::phonelink::{
    LinkClient, NOT_RUNNING, PhoneConfig, PhoneWatch, connected_from, qr_link,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pikko-phonelink-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Answers each line with the next reply; records what it was asked.
fn serve(sock: PathBuf, replies: Vec<&'static str>) -> tokio::task::JoinHandle<Vec<Value>> {
    let l = UnixListener::bind(sock).unwrap();
    tokio::spawn(async move {
        let mut seen = Vec::new();
        for r in replies {
            let (s, _) = l.accept().await.unwrap();
            let (rd, mut wr) = s.into_split();
            let mut lines = BufReader::new(rd).lines();
            let line = lines.next_line().await.unwrap().unwrap();
            seen.push(serde_json::from_str(&line).unwrap());
            wr.write_all(format!("{r}\n").as_bytes()).await.unwrap();
        }
        seen
    })
}

#[tokio::test]
async fn a_command_goes_out_as_one_line_and_the_reply_comes_back() {
    let d = scratch("call");
    let sock = d.join("link.sock");
    let srv = serve(sock.clone(), vec![r#"{"ok":true,"phones":[]}"#]);
    let c = LinkClient::new(&sock);
    let r = c.call(json!({"cmd": "phones"})).await.unwrap();
    assert_eq!(r["phones"], json!([]));
    assert_eq!(srv.await.unwrap(), vec![json!({"cmd": "phones"})]);
}

#[tokio::test]
async fn a_refusal_is_the_services_own_words() {
    let d = scratch("refuse");
    let sock = d.join("link.sock");
    let _srv = serve(
        sock.clone(),
        vec![r#"{"ok":false,"error":"No such phone."}"#],
    );
    let err = LinkClient::new(&sock)
        .call(json!({"cmd": "remove", "id": "x"}))
        .await
        .unwrap_err();
    assert_eq!(err, "No such phone.");
}

#[tokio::test]
async fn no_service_says_so_plainly() {
    let d = scratch("down");
    let err = LinkClient::new(d.join("link.sock"))
        .call(json!({"cmd": "phones"}))
        .await
        .unwrap_err();
    assert_eq!(err, NOT_RUNNING);
}

#[tokio::test]
async fn a_reply_that_is_not_json_is_not_believed() {
    let d = scratch("junk");
    let sock = d.join("link.sock");
    let _srv = serve(sock.clone(), vec!["not json at all"]);
    let err = LinkClient::new(&sock)
        .call(json!({"cmd": "phones"}))
        .await
        .unwrap_err();
    assert_eq!(err, NOT_RUNNING);
}

#[test]
fn the_control_socket_is_beside_agentds() {
    let c = LinkClient::beside(std::path::Path::new("/run/user/1000/pikko/agentd.sock"));
    assert_eq!(
        c.socket(),
        std::path::Path::new("/run/user/1000/pikko/link.sock")
    );
}

#[test]
fn the_switch_is_a_file_and_off_by_default() {
    let d = scratch("switch");
    let c = PhoneConfig::new(d.join("pikko"));
    assert!(!c.is_on());
    c.set_on(true).unwrap();
    assert!(c.is_on());
    assert!(d.join("pikko/phone-control-on").exists());
    c.set_on(true).unwrap(); // twice is fine
    c.set_on(false).unwrap();
    assert!(!c.is_on());
    c.set_on(false).unwrap(); // and off twice
}

#[test]
fn nothing_is_available_until_a_relay_and_a_phone_page_are_set() {
    let d = scratch("cfg");
    let c = PhoneConfig::new(d.clone());
    assert_eq!(c.relay(), None);
    assert!(!c.available());
    std::fs::write(d.join("link-relay"), "wss://relay.example.test/\n").unwrap();
    assert_eq!(c.relay().as_deref(), Some("wss://relay.example.test/"));
    assert!(!c.available(), "the phone page is missing");
    std::fs::write(d.join("link-pwa"), "https://phone.example.test").unwrap();
    assert!(c.available());
}

#[test]
fn odd_addresses_are_not_used() {
    let d = scratch("odd");
    let c = PhoneConfig::new(d.clone());
    for bad in [
        "",
        "   ",
        "relay.example.test",
        "http://relay.example.test",
        "wss://a b",
        "wss://x#y",
        "ftp://x",
    ] {
        std::fs::write(d.join("link-relay"), bad).unwrap();
        assert_eq!(c.relay(), None, "{bad:?}");
    }
    for bad in [
        "",
        "ftp://x",
        "https://a b",
        "https://x#frag",
        "javascript:alert(1)",
    ] {
        std::fs::write(d.join("link-pwa"), bad).unwrap();
        assert_eq!(c.pwa(), None, "{bad:?}");
    }
    // Plain http and ws only for the machine's own loopback.
    std::fs::write(d.join("link-pwa"), "http://localhost:8080").unwrap();
    assert_eq!(c.pwa().as_deref(), Some("http://localhost:8080"));
}

#[test]
fn the_qr_link_keeps_the_secret_after_the_hash() {
    assert_eq!(
        qr_link("https://phone.example.test/", "v=1&r=ab"),
        "https://phone.example.test/#v=1&r=ab"
    );
    assert_eq!(
        qr_link("https://phone.example.test", "v=1&r=ab"),
        "https://phone.example.test/#v=1&r=ab"
    );
}

#[test]
fn connected_names_are_read_and_cleaned() {
    let r =
        json!({"ok": true, "connected": ["Pixel 8", "Aman\u{202e}'s phone\n", ""], "paired": 3});
    assert_eq!(connected_from(&r), vec!["Pixel 8", "Aman's phone"]);
    assert!(connected_from(&json!({"ok": true})).is_empty());
    assert!(connected_from(&json!({"connected": "Pixel"})).is_empty());
    let many: Vec<String> = (0..20).map(|i| format!("P{i}")).collect();
    assert_eq!(connected_from(&json!({"connected": many})).len(), 6);
}

#[test]
fn the_watch_speaks_only_when_who_is_connected_changes() {
    let mut w = PhoneWatch::new();
    assert_eq!(
        w.update(vec![]),
        None,
        "nothing at the start is not a change"
    );
    assert_eq!(
        w.update(vec!["Pixel 8".into()]),
        Some(vec!["Pixel 8".to_string()])
    );
    assert_eq!(w.update(vec!["Pixel 8".into()]), None);
    assert_eq!(w.update(vec![]), Some(vec![]));
    assert_eq!(w.update(vec![]), None);
}

#[test]
fn the_qr_is_a_square_of_zeros_and_ones_that_holds_the_link() {
    use pikko_shell_core::phonelink::qr_rows;
    let link = qr_link(
        "https://phone.example.test",
        "v=1&r=00112233445566778899aabbccddeeff&k=00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff&s=00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff&u=wss%3A%2F%2Frelay.example.test",
    );
    let rows = qr_rows(&link).unwrap();
    assert!(rows.len() >= 21 && rows.len() <= 85, "{}", rows.len());
    assert!(
        rows.iter()
            .all(|r| r.len() == rows.len() && r.bytes().all(|b| b == b'0' || b == b'1'))
    );
    // The three finder squares: the top-left corner starts with seven dark squares.
    assert!(rows[0].starts_with("1111111"));
    // Too long for any code: no QR, not a crash.
    assert!(qr_rows(&"x".repeat(5000)).is_none());
}
