//! Settings' "Control from your phone" card. The link service
//! (`pikko-linkd`) does the real work; this module is the card's way to talk
//! to its local control socket, through [`LinkPort`] (a fake in unit tests,
//! the socket in the host).
//!
//! Rules this module keeps:
//! - The switch is a file (`PhoneConfig`); turning it off stops the service
//!   within seconds and leaves the paired phones in place.
//! - Nothing is offered until a relay and a phone page are set up: the card
//!   then says "Phone control isn't available yet", and no call reaches the
//!   service. Neither address has a default.
//! - The page never names an address: the QR's link is made here from the two
//!   configured addresses and what the service says.
//! - A phone's name is outside text. It is cleaned and cut, and shown only as
//!   text.
//! - The service's refusals are shown in its own words.

use async_trait::async_trait;
use pikko_app_bridge::{PhoneInfoReply, PhoneLevel, PhonePairing, PhoneQrReply, PhoneView};
use pikko_shell_core::menubar::plain_text;
use pikko_shell_core::phonelink::{MAX_PHONE_NAME, PhoneConfig, qr_link, qr_rows};
use serde_json::{Value, json};

pub const NOT_AVAILABLE: &str = "Phone control isn't available yet.";
pub const TURN_ON_FIRST: &str = "Turn on Phone control first.";
const NOT_SAVED: &str = "I couldn't save that choice.";
const BAD_QR: &str = "I couldn't make the code. Try again.";
const MAX_PHONES: usize = 50;

/// The link service's control socket, as the card uses it. Errors are plain
/// words (the service isn't running, or its own refusal).
#[async_trait(?Send)]
pub trait LinkPort {
    async fn call(&self, cmd: Value) -> Result<Value, String>;
    /// Asks the user session to start the service (the switch file is
    /// already there). Best effort: the card keeps asking until it answers.
    fn start_service(&self);
}

pub struct Phone {
    cfg: PhoneConfig,
}

impl Phone {
    pub fn production() -> Phone {
        Phone::new(PhoneConfig::from_env())
    }

    pub fn new(cfg: PhoneConfig) -> Phone {
        Phone { cfg }
    }

    fn ready(&self) -> Result<(), String> {
        if !self.cfg.available() {
            return Err(NOT_AVAILABLE.into());
        }
        if !self.cfg.is_on() {
            return Err(TURN_ON_FIRST.into());
        }
        Ok(())
    }

    /// The switch, the phones and where a pairing is.
    pub async fn info(&self, link: &dyn LinkPort) -> Result<Value, String> {
        to_json(&self.view(link).await)
    }

    async fn view(&self, link: &dyn LinkPort) -> PhoneInfoReply {
        let available = self.cfg.available();
        let on = self.cfg.is_on();
        let mut reply = PhoneInfoReply {
            available,
            on,
            running: false,
            phones: Vec::new(),
            pairing: PhonePairing::Idle,
        };
        if !(available && on) {
            return reply;
        }
        let Ok(phones) = link.call(json!({"cmd": "phones"})).await else {
            return reply;
        };
        reply.running = true;
        reply.phones = phones["phones"]
            .as_array()
            .map(|a| a.iter().filter_map(phone_view).take(MAX_PHONES).collect())
            .unwrap_or_default();
        if let Ok(p) = link.call(json!({"cmd": "pair_status"})).await {
            reply.pairing = pairing_of(&p);
        }
        reply
    }

    /// The switch. On needs both addresses; off stops a pairing in progress
    /// and the service goes by itself.
    pub async fn set_on(&self, link: &dyn LinkPort, on: bool) -> Result<Value, String> {
        if on {
            if !self.cfg.available() {
                return Err(NOT_AVAILABLE.into());
            }
            self.cfg.set_on(true).map_err(|_| NOT_SAVED.to_string())?;
            link.start_service();
        } else {
            let _ = link.call(json!({"cmd": "pair_cancel"})).await;
            self.cfg.set_on(false).map_err(|_| NOT_SAVED.to_string())?;
        }
        self.info(link).await
    }

    /// A new QR, good for five minutes.
    pub async fn pair_start(&self, link: &dyn LinkPort) -> Result<Value, String> {
        self.ready()?;
        let r = link.call(json!({"cmd": "pair_start"})).await?;
        let pwa = self.cfg.pwa().ok_or_else(|| NOT_AVAILABLE.to_string())?;
        let fragment = r["fragment"].as_str().ok_or_else(|| BAD_QR.to_string())?;
        let url = qr_link(&pwa, fragment);
        let rows = qr_rows(&url).ok_or_else(|| BAD_QR.to_string())?;
        to_json(&PhoneQrReply {
            rows,
            link: url,
            expires_in: r["expires_in"].as_u64().unwrap_or(300).min(3600) as u32,
        })
    }

    pub async fn pair_cancel(&self, link: &dyn LinkPort) -> Result<Value, String> {
        self.relay(link, json!({"cmd": "pair_cancel"})).await
    }

    /// Allow, for the code on screen. A different code (another phone took
    /// its place) allows nothing.
    pub async fn allow(&self, link: &dyn LinkPort, code: &str) -> Result<Value, String> {
        self.relay(link, json!({"cmd": "pair_allow", "code": code}))
            .await
    }

    pub async fn deny(&self, link: &dyn LinkPort) -> Result<Value, String> {
        self.relay(link, json!({"cmd": "pair_deny"})).await
    }

    pub async fn remove(&self, link: &dyn LinkPort, id: &str) -> Result<Value, String> {
        self.relay(link, json!({"cmd": "remove", "id": id})).await
    }

    pub async fn remove_all(&self, link: &dyn LinkPort) -> Result<Value, String> {
        self.relay(link, json!({"cmd": "remove_all"})).await
    }

    /// One command that changes something, then the card's state again.
    async fn relay(&self, link: &dyn LinkPort, cmd: Value) -> Result<Value, String> {
        self.ready()?;
        link.call(cmd).await?;
        self.info(link).await
    }
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|_| "I couldn't understand that answer.".to_string())
}

fn phone_view(p: &Value) -> Option<PhoneView> {
    let id = p["id"].as_str().filter(|s| {
        !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric())
    })?;
    let name = plain_text(p["name"].as_str().unwrap_or(""), MAX_PHONE_NAME);
    Some(PhoneView {
        id: id.to_string(),
        name: if name.is_empty() {
            "A phone".into()
        } else {
            name
        },
        // Anything unknown is the narrower level.
        level: match p["level"].as_str() {
            Some("view_and_approve") => PhoneLevel::ViewAndApprove,
            _ => PhoneLevel::ViewOnly,
        },
        paired_unix: p["paired_unix"].as_u64().unwrap_or(0),
        connected: p["connected"].as_bool().unwrap_or(false),
    })
}

fn pairing_of(p: &Value) -> PhonePairing {
    let secs = |v: &Value| v["expires_in"].as_u64().unwrap_or(0).min(3600) as u32;
    match p["state"].as_str() {
        Some("waiting") => PhonePairing::Waiting {
            expires_in: secs(p),
        },
        Some("request") => {
            let code = p["code"].as_str().unwrap_or("");
            if code.len() != 4 || !code.bytes().all(|b| b.is_ascii_digit()) {
                return PhonePairing::Idle;
            }
            let name = plain_text(p["name"].as_str().unwrap_or(""), MAX_PHONE_NAME);
            PhonePairing::Request {
                name: if name.is_empty() {
                    "A phone".into()
                } else {
                    name
                },
                code: code.to_string(),
                expires_in: secs(p),
            }
        }
        _ => PhonePairing::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// Answers each command by name; records every command it was given.
    #[derive(Default)]
    struct Fake {
        replies: RefCell<HashMap<&'static str, Result<Value, String>>>,
        seen: RefCell<Vec<Value>>,
        started: RefCell<u32>,
    }

    impl Fake {
        fn say(&self, cmd: &'static str, r: Result<Value, String>) {
            self.replies.borrow_mut().insert(cmd, r);
        }
        fn cmds(&self) -> Vec<String> {
            self.seen
                .borrow()
                .iter()
                .map(|v| v["cmd"].as_str().unwrap().to_string())
                .collect()
        }
    }

    #[async_trait(?Send)]
    impl LinkPort for Fake {
        async fn call(&self, cmd: Value) -> Result<Value, String> {
            self.seen.borrow_mut().push(cmd.clone());
            self.replies
                .borrow()
                .get(cmd["cmd"].as_str().unwrap())
                .cloned()
                .unwrap_or_else(|| Err("Phone control isn't running.".into()))
        }
        fn start_service(&self) {
            *self.started.borrow_mut() += 1;
        }
    }

    fn dir(name: &str, relay: bool, pwa: bool, on: bool) -> PhoneConfig {
        let d = std::env::temp_dir().join(format!(
            "pikko-settings-phone-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        if relay {
            std::fs::write(d.join("link-relay"), "wss://relay.example.test").unwrap();
        }
        if pwa {
            std::fs::write(d.join("link-pwa"), "https://phone.example.test").unwrap();
        }
        let c = PhoneConfig::new(&d);
        if on {
            c.set_on(true).unwrap();
        }
        c
    }

    fn run<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }

    fn ok(extra: Value) -> Result<Value, String> {
        let mut v = json!({"ok": true});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        Ok(v)
    }

    #[test]
    fn with_no_relay_it_says_not_available_and_asks_the_service_nothing() {
        let link = Fake::default();
        let p = Phone::new(dir("none", false, false, false));
        let v = run(p.info(&link)).unwrap();
        assert_eq!(v["available"], false);
        assert_eq!(v["on"], false);
        assert_eq!(v["phones"], json!([]));
        assert!(link.cmds().is_empty());
        assert_eq!(run(p.set_on(&link, true)).unwrap_err(), NOT_AVAILABLE);
        assert_eq!(run(p.pair_start(&link)).unwrap_err(), NOT_AVAILABLE);
        assert!(link.cmds().is_empty());
        assert_eq!(*link.started.borrow(), 0);
    }

    #[test]
    fn a_relay_without_a_phone_page_is_still_not_available() {
        let link = Fake::default();
        let p = Phone::new(dir("half", true, false, false));
        assert_eq!(run(p.info(&link)).unwrap()["available"], false);
    }

    #[test]
    fn the_switch_starts_and_stops_the_service() {
        let link = Fake::default();
        let cfg = dir("switch", true, true, false);
        let p = Phone::new(cfg.clone());
        let v = run(p.info(&link)).unwrap();
        assert_eq!(
            (
                v["available"].clone(),
                v["on"].clone(),
                v["running"].clone()
            ),
            (json!(true), json!(false), json!(false))
        );
        assert!(link.cmds().is_empty(), "off asks nothing");
        let v = run(p.set_on(&link, true)).unwrap();
        assert_eq!(v["on"], true);
        assert!(cfg.is_on());
        assert_eq!(*link.started.borrow(), 1);
        assert_eq!(v["running"], false, "the service has not answered yet");
        let v = run(p.set_on(&link, false)).unwrap();
        assert_eq!(v["on"], false);
        assert!(!cfg.is_on());
        assert!(link.cmds().contains(&"pair_cancel".to_string()));
    }

    #[test]
    fn the_phones_are_listed_with_cleaned_names_and_the_narrow_level_for_unknowns() {
        let link = Fake::default();
        link.say("phones", ok(json!({"phones": [
            {"id": "ab12", "name": "Pixel\u{202e} 8", "level": "view_and_approve", "paired_unix": 1700000000u64, "connected": true},
            {"id": "cd34", "name": "", "level": "remote_hands", "paired_unix": 5, "connected": false},
            {"id": "../x", "name": "Bad id", "level": "view_only"},
        ]})));
        link.say("pair_status", ok(json!({"state": "idle"})));
        let p = Phone::new(dir("list", true, true, true));
        let v = run(p.info(&link)).unwrap();
        assert_eq!(v["running"], true);
        assert_eq!(
            v["phones"].as_array().unwrap().len(),
            2,
            "the bad id is dropped"
        );
        assert_eq!(v["phones"][0]["name"], "Pixel 8");
        assert_eq!(v["phones"][0]["level"], "view_and_approve");
        assert_eq!(v["phones"][0]["connected"], true);
        assert_eq!(v["phones"][1]["name"], "A phone");
        assert_eq!(v["phones"][1]["level"], "view_only");
        assert_eq!(v["pairing"], json!({"state": "idle"}));
    }

    #[test]
    fn the_allow_prompt_carries_the_name_and_the_code() {
        let link = Fake::default();
        link.say("phones", ok(json!({"phones": []})));
        link.say(
            "pair_status",
            ok(json!({"state": "request", "name": "Pixel 8", "code": "4821", "expires_in": 118})),
        );
        let p = Phone::new(dir("req", true, true, true));
        let v = run(p.info(&link)).unwrap();
        assert_eq!(
            v["pairing"],
            json!({"state": "request", "name": "Pixel 8", "code": "4821", "expires_in": 118})
        );
        // A code that isn't four digits is not shown.
        link.say(
            "pair_status",
            ok(json!({"state": "request", "name": "X", "code": "<b>", "expires_in": 1})),
        );
        assert_eq!(
            run(p.info(&link)).unwrap()["pairing"],
            json!({"state": "idle"})
        );
    }

    #[test]
    fn pairing_makes_a_qr_for_the_phone_page_with_the_secret_after_the_hash() {
        let link = Fake::default();
        link.say(
            "pair_start",
            ok(json!({"room": "r", "fragment": "v=1&r=aa&s=bb", "expires_in": 300})),
        );
        let p = Phone::new(dir("qr", true, true, true));
        let v = run(p.pair_start(&link)).unwrap();
        assert_eq!(v["link"], "https://phone.example.test/#v=1&r=aa&s=bb");
        assert_eq!(v["expires_in"], 300);
        let rows = v["rows"].as_array().unwrap();
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|r| r.as_str().unwrap().len() == rows.len()));
    }

    #[test]
    fn pairing_needs_the_switch_and_passes_the_services_own_refusal_on() {
        let link = Fake::default();
        let off = Phone::new(dir("qroff", true, true, false));
        assert_eq!(run(off.pair_start(&link)).unwrap_err(), TURN_ON_FIRST);
        assert!(link.cmds().is_empty());
        link.say(
            "pair_start",
            Err("I couldn't reach the relay, so I can't pair a phone right now.".into()),
        );
        let on = Phone::new(dir("qron", true, true, true));
        assert_eq!(
            run(on.pair_start(&link)).unwrap_err(),
            "I couldn't reach the relay, so I can't pair a phone right now."
        );
    }

    #[test]
    fn allow_deny_remove_and_remove_all_go_to_the_service_then_list_again() {
        let link = Fake::default();
        for c in [
            "pair_allow",
            "pair_deny",
            "remove",
            "remove_all",
            "pair_cancel",
        ] {
            link.say(c, ok(json!({})));
        }
        link.say("phones", ok(json!({"phones": []})));
        link.say("pair_status", ok(json!({"state": "idle"})));
        let p = Phone::new(dir("acts", true, true, true));
        run(p.allow(&link, "4821")).unwrap();
        run(p.deny(&link)).unwrap();
        run(p.remove(&link, "ab12")).unwrap();
        run(p.remove_all(&link)).unwrap();
        run(p.pair_cancel(&link)).unwrap();
        let seen = link.seen.borrow();
        assert!(seen.contains(&json!({"cmd": "pair_allow", "code": "4821"})));
        assert!(seen.contains(&json!({"cmd": "remove", "id": "ab12"})));
        assert!(seen.contains(&json!({"cmd": "remove_all"})));
        assert!(seen.contains(&json!({"cmd": "pair_deny"})));
        assert_eq!(seen.iter().filter(|v| v["cmd"] == "phones").count(), 5);
    }

    #[test]
    fn a_refused_allow_shows_the_services_words() {
        let link = Fake::default();
        link.say(
            "pair_allow",
            Err("That isn't the code on screen now.".into()),
        );
        let p = Phone::new(dir("wrong", true, true, true));
        assert_eq!(
            run(p.allow(&link, "0000")).unwrap_err(),
            "That isn't the code on screen now."
        );
    }

    #[test]
    fn calls_with_the_switch_off_never_reach_the_service() {
        let link = Fake::default();
        let p = Phone::new(dir("offcalls", true, true, false));
        assert_eq!(run(p.remove_all(&link)).unwrap_err(), TURN_ON_FIRST);
        assert_eq!(run(p.allow(&link, "4821")).unwrap_err(), TURN_ON_FIRST);
        assert!(link.cmds().is_empty());
    }
}
