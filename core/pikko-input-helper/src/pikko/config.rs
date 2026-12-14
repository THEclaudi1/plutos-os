//! What the Pikko backend needs from its environment, read once at start-up.
//! Pure (the environment is passed in), so every platform tests it.

use std::ffi::OsString;
use std::path::PathBuf;

use pikko_agent::computer::NeverShow;

/// Said whenever the helper is not inside the Pikko desktop session with its
/// trusted socket.
pub const NEED_SESSION: &str = "I need the Plutos desktop session.";

#[derive(Debug, Clone)]
pub struct PikkoConfig {
    pub never_show: NeverShow,
    /// The trusted Wayland socket, from `WAYLAND_DISPLAY`. Always absolute:
    /// a bare name would be the apps' restricted socket, or nothing.
    pub display: PathBuf,
    /// Capture through `wlr-screencopy` even where `ext-image-copy-capture`
    /// exists (a test seam; `false` in every shipped build).
    pub force_screencopy: bool,
}

impl PikkoConfig {
    /// `env` answers environment lookups (`std::env::var_os` in the binary).
    pub fn from_env(
        env: impl Fn(&str) -> Option<OsString>,
        never_show: NeverShow,
    ) -> Result<Self, String> {
        let wayland = env("XDG_SESSION_TYPE").is_some_and(|t| t == "wayland");
        let display = env("WAYLAND_DISPLAY")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from);
        match display {
            Some(display) if wayland && display.is_absolute() => Ok(Self {
                never_show,
                display,
                force_screencopy: force_screencopy(&env),
            }),
            _ => Err(NEED_SESSION.into()),
        }
    }
}

#[cfg(feature = "test-hooks")]
fn force_screencopy(env: &impl Fn(&str) -> Option<OsString>) -> bool {
    env("PIKKO_HELPER_FORCE_SCREENCOPY").is_some_and(|v| v == "1")
}

#[cfg(not(feature = "test-hooks"))]
fn force_screencopy(_env: &impl Fn(&str) -> Option<OsString>) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| OsString::from(v))
        }
    }

    #[test]
    fn an_absolute_display_in_a_wayland_session_is_accepted() {
        let c = PikkoConfig::from_env(
            env(&[
                ("XDG_SESSION_TYPE", "wayland"),
                ("WAYLAND_DISPLAY", "/run/user/1000/pikko-wl/wayland-0"),
            ]),
            NeverShow::default(),
        )
        .unwrap();
        assert_eq!(
            c.display,
            PathBuf::from("/run/user/1000/pikko-wl/wayland-0")
        );
        assert!(!c.force_screencopy);
    }

    #[test]
    fn anything_else_gets_the_plain_words() {
        let cases: &[&'static [(&str, &str)]] = &[
            &[],
            &[("XDG_SESSION_TYPE", "wayland")],
            &[("XDG_SESSION_TYPE", "wayland"), ("WAYLAND_DISPLAY", "")],
            &[
                ("XDG_SESSION_TYPE", "wayland"),
                ("WAYLAND_DISPLAY", "wayland-0"),
            ],
            &[
                ("XDG_SESSION_TYPE", "x11"),
                ("WAYLAND_DISPLAY", "/run/x/wayland-0"),
            ],
            &[("WAYLAND_DISPLAY", "/run/x/wayland-0")],
        ];
        for pairs in cases {
            let err = PikkoConfig::from_env(env(pairs), NeverShow::default()).unwrap_err();
            assert_eq!(err, NEED_SESSION, "{pairs:?}");
        }
    }
}
