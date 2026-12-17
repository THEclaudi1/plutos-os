//! Sleep, restart and shut down from the sign-in screen, through logind's
//! non-interactive calls (`PowerOff(false)`, `Reboot(false)`, `Suspend(false)`).
//! logind may refuse (other people are signed in, an app holds an inhibitor);
//! then the greeter says who is signed in.

use pikko_bridge::GreeterPowerAction;
use pikko_login::sessions::LiveSession;
use pikko_signin_core::users::LoginUser;
use pikko_signin_core::words::{GreeterPower, power_denied_words};
use zbus::{Connection, proxy};

#[proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login1 {
    fn power_off(&self, interactive: bool) -> zbus::Result<()>;
    fn reboot(&self, interactive: bool) -> zbus::Result<()>;
    fn suspend(&self, interactive: bool) -> zbus::Result<()>;
}

/// Asks logind. Never interactive: a refusal is an error, not a prompt.
pub async fn request(conn: &Connection, action: GreeterPowerAction) -> zbus::Result<()> {
    let m = Login1Proxy::new(conn).await?;
    match action {
        GreeterPowerAction::Sleep => m.suspend(false).await,
        GreeterPowerAction::Restart => m.reboot(false).await,
        GreeterPowerAction::ShutDown => m.power_off(false).await,
    }
}

/// The names of the people signed in (one session of class `user` on
/// `seat0` each), by the name the greeter shows for them.
pub fn signed_in_names(live: &[LiveSession], users: &[LoginUser]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for s in live {
        if s.class != "user" || s.seat.as_deref() != Some("seat0") {
            continue;
        }
        let name = users
            .iter()
            .find(|u| u.uid == s.uid)
            .map_or_else(|| s.name.clone(), |u| u.display.clone());
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// What to say when logind refused.
pub fn denied(action: GreeterPowerAction, others: &[String]) -> String {
    let which = match action {
        GreeterPowerAction::Sleep => GreeterPower::Sleep,
        GreeterPowerAction::Restart => GreeterPower::Restart,
        GreeterPowerAction::ShutDown => GreeterPower::ShutDown,
    };
    let words = power_denied_words(which, others);
    if !words.is_empty() && !others.is_empty() {
        return words;
    }
    match action {
        GreeterPowerAction::Sleep => "This computer can't sleep right now.".to_owned(),
        GreeterPowerAction::Restart => "This computer can't restart right now.".to_owned(),
        GreeterPowerAction::ShutDown => "This computer can't shut down right now.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(id: &str, uid: u32, name: &str, class: &str, seat: Option<&str>) -> LiveSession {
        LiveSession {
            id: id.into(),
            uid,
            name: name.into(),
            class: class.into(),
            seat: seat.map(str::to_owned),
            active: true,
        }
    }

    #[test]
    fn names_are_the_signed_in_people_once_each() {
        let users = vec![LoginUser {
            uid: 1000,
            name: "ubuntu".into(),
            display: "Asha".into(),
            avatar: None,
            signed_in: true,
        }];
        let sessions = vec![
            live("1", 1000, "ubuntu", "user", Some("seat0")),
            live("2", 1000, "ubuntu", "user", Some("seat0")),
            live("3", 1001, "ravi", "user", Some("seat0")),
            live("4", 0, "root", "greeter", Some("seat0")),
            live("5", 1002, "remote", "user", None),
        ];
        assert_eq!(signed_in_names(&sessions, &users), ["Asha", "ravi"]);
    }

    #[test]
    fn denial_words() {
        let others = vec!["Asha".to_owned(), "Ravi".to_owned()];
        assert_eq!(
            denied(GreeterPowerAction::ShutDown, &others),
            "Other people are signed in (Asha, Ravi). Sign in as one of them to shut down."
        );
        assert_eq!(
            denied(GreeterPowerAction::Restart, &others),
            "Other people are signed in (Asha, Ravi). Sign in as one of them to restart."
        );
        assert_eq!(
            denied(GreeterPowerAction::Sleep, &others),
            "This computer can't sleep right now."
        );
        assert_eq!(
            denied(GreeterPowerAction::ShutDown, &[]),
            "This computer can't shut down right now."
        );
    }
}
