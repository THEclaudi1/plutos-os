//! Fixed wording for the greeter.

pub const FORGOT_STEPS: [&str; 2] = [
    "Ask someone who has an administrator account on this computer to set a new password for you in Settings.",
    "If no one else can, restart, choose Plutos recovery from the start-up menu, open a terminal there, and type passwd followed by your user name.",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GreeterPower {
    Sleep,
    Restart,
    ShutDown,
}

/// Sleep never needs it, so it gives an empty string.
pub fn power_denied_words(a: GreeterPower, others: &[String]) -> String {
    let verb = match a {
        GreeterPower::Sleep => return String::new(),
        GreeterPower::Restart => "restart",
        GreeterPower::ShutDown => "shut down",
    };
    format!(
        "Other people are signed in ({}). Sign in as one of them to {verb}.",
        others.join(", ")
    )
}

/// The lock screen's plain words (the lock page mirrors them).
pub const LOCK_WRONG: &str = "That password didn't work. Try again.";
pub const LOCK_TOO_MANY_TRIES: &str = "Too many tries. Wait a few minutes and try again.";
pub const LOCK_NEEDS_NEW_PASSWORD: &str =
    "Your password has expired. Ask an administrator to reset it.";
pub const LOCK_UNAVAILABLE: &str = "Plutos can't check passwords right now.";
pub const LOCK_CAPS: &str = "Caps Lock is on.";
