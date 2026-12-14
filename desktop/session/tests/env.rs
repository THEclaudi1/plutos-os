use std::path::{Path, PathBuf};

use pikko_session::env::{
    IMPORTED_NAMES, LABWC_BIN, apps_socket_candidates, imported_env, real_display_path,
    session_env, trusted_env_contents, wl_dir,
};
use pikko_shell_core::layout::XkbLayout;

fn get<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Final review (session m2): labwc is started by absolute path, never
/// found on PATH, and keeps the name `labwc` (ruling P12).
#[test]
fn labwc_is_started_by_absolute_path() {
    let p = Path::new(LABWC_BIN);
    assert!(p.is_absolute());
    assert_eq!(p.file_name().and_then(|n| n.to_str()), Some("labwc"));
    assert_eq!(LABWC_BIN, "/usr/bin/labwc");
}

#[test]
fn session_env_has_pikko_desktop() {
    let env = session_env(None);
    assert_eq!(get(&env, "XDG_CURRENT_DESKTOP"), Some("Pikko:wlroots"));
    assert_eq!(get(&env, "XDG_SESSION_DESKTOP"), Some("pikko"));
    assert_eq!(get(&env, "MOZ_ENABLE_WAYLAND"), Some("1"));
    assert_eq!(get(&env, "QT_QPA_PLATFORM"), Some("wayland;xcb"));
    assert_eq!(get(&env, "ELECTRON_OZONE_PLATFORM_HINT"), Some("auto"));
    assert_eq!(get(&env, "XKB_DEFAULT_LAYOUT"), None);
    assert_eq!(get(&env, "XKB_DEFAULT_VARIANT"), None);
}

#[test]
fn session_env_stops_labwc_exporting_the_real_socket() {
    // labwc on DRM otherwise runs dbus-update-activation-environment and
    // systemctl --user import-environment with its own WAYLAND_DISPLAY.
    assert_eq!(
        get(&session_env(None), "LABWC_UPDATE_ACTIVATION_ENV"),
        Some("false")
    );
}

#[test]
fn session_env_carries_the_keyboard_layout() {
    let xkb = XkbLayout {
        layouts: "us,in".into(),
        variants: ",tam".into(),
    };
    let env = session_env(Some(&xkb));
    assert_eq!(get(&env, "XKB_DEFAULT_LAYOUT"), Some("us,in"));
    assert_eq!(get(&env, "XKB_DEFAULT_VARIANT"), Some(",tam"));
    assert_eq!(get(&env, "XDG_CURRENT_DESKTOP"), Some("Pikko:wlroots"));
}

#[test]
fn wl_dir_is_in_the_runtime_dir() {
    assert_eq!(
        wl_dir(Path::new("/run/user/1000")),
        PathBuf::from("/run/user/1000/pikko-wl")
    );
}

#[test]
fn a_display_name_is_found_in_the_runtime_dir() {
    assert_eq!(
        real_display_path("wayland-0", Path::new("/run/user/1000")),
        Some(PathBuf::from("/run/user/1000/wayland-0"))
    );
}

#[test]
fn an_absolute_display_is_used_as_it_is() {
    assert_eq!(
        real_display_path(
            "/run/user/1000/pikko-wl/wayland-0",
            Path::new("/run/user/1000")
        ),
        Some(PathBuf::from("/run/user/1000/pikko-wl/wayland-0"))
    );
}

#[test]
fn an_empty_display_is_refused() {
    assert_eq!(real_display_path("", Path::new("/run/user/1000")), None);
}

#[test]
fn trusted_env_holds_the_display_as_given() {
    assert_eq!(
        trusted_env_contents("wayland-0").as_deref(),
        Some("WAYLAND_DISPLAY=wayland-0\n")
    );
    assert_eq!(
        trusted_env_contents("/run/user/1000/pikko-wl/wayland-0").as_deref(),
        Some("WAYLAND_DISPLAY=/run/user/1000/pikko-wl/wayland-0\n")
    );
}

#[test]
fn trusted_env_refuses_what_systemd_would_misread() {
    assert_eq!(trusted_env_contents(""), None);
    assert_eq!(
        trusted_env_contents("wayland-0\nLD_PRELOAD=/tmp/x.so"),
        None
    );
    assert_eq!(trusted_env_contents("way\0land"), None);
    assert_eq!(trusted_env_contents("a\"b"), None);
    assert_eq!(trusted_env_contents("a\\b"), None);
    assert_eq!(trusted_env_contents(" wayland-0"), None);
}

#[test]
fn imported_env_points_apps_at_the_restricted_socket() {
    let vars = |k: &str| match k {
        "XDG_CURRENT_DESKTOP" => Some("Pikko:wlroots".to_string()),
        "XDG_SESSION_ID" => Some("3".to_string()),
        "WAYLAND_DISPLAY" => Some("wayland-0".to_string()),
        "LD_PRELOAD" => Some("/tmp/x.so".to_string()),
        _ => None,
    };
    let env = imported_env("wayland-1", vars);
    assert_eq!(
        env,
        vec![
            ("WAYLAND_DISPLAY".to_string(), "wayland-1".to_string()),
            (
                "XDG_CURRENT_DESKTOP".to_string(),
                "Plutos:wlroots".to_string()
            ),
            ("XDG_SESSION_ID".to_string(), "3".to_string()),
        ]
    );
}

#[test]
fn imported_env_carries_the_harmless_session_variables() {
    let vars = |k: &str| match k {
        "DISPLAY" => Some(":0".to_string()),
        "XDG_SESSION_TYPE" => Some("wayland".to_string()),
        "XDG_SESSION_DESKTOP" => Some("pikko".to_string()),
        "XCURSOR_THEME" => Some("Yaru".to_string()),
        "XCURSOR_SIZE" => Some("24".to_string()),
        _ => None,
    };
    let env = imported_env("wayland-1", vars);
    assert_eq!(get(&env, "DISPLAY"), Some(":0"));
    assert_eq!(get(&env, "XDG_SESSION_TYPE"), Some("wayland"));
    assert_eq!(get(&env, "XDG_SESSION_DESKTOP"), Some("pikko"));
    assert_eq!(get(&env, "XCURSOR_THEME"), Some("Yaru"));
    assert_eq!(get(&env, "XCURSOR_SIZE"), Some("24"));
    assert_eq!(get(&env, "XDG_SESSION_ID"), None);
}

#[test]
fn every_imported_name_is_unset_again() {
    let all = |k: &str| Some(format!("v-{k}"));
    let env = imported_env("wayland-1", all);
    let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, IMPORTED_NAMES);
}

#[test]
fn apps_socket_is_a_numbered_wayland_name_that_snaps_may_use() {
    let runtime = Path::new("/run/user/1000");
    let real = Path::new("/run/user/1000/wayland-0");
    let c: Vec<String> = apps_socket_candidates(runtime, real).take(3).collect();
    assert_eq!(c, vec!["wayland-1", "wayland-2", "wayland-3"]);
}

#[test]
fn apps_socket_never_takes_the_real_sockets_name() {
    let runtime = Path::new("/run/user/1000");
    let c: Vec<String> = apps_socket_candidates(runtime, Path::new("/run/user/1000/wayland-1"))
        .take(2)
        .collect();
    assert_eq!(c, vec!["wayland-2", "wayland-3"]);
    // The real socket elsewhere (pikko-labwc's pikko-wl/) blocks no name.
    let c: Vec<String> =
        apps_socket_candidates(runtime, Path::new("/run/user/1000/pikko-wl/wayland-1"))
            .take(1)
            .collect();
    assert_eq!(c, vec!["wayland-1"]);
}

#[test]
fn dark_scheme_is_set_only_when_writable_and_never_chosen() {
    use pikko_session::env::wants_dark_scheme;
    assert!(wants_dark_scheme("true\n", "'default'\n"));
    // The user chose a scheme (light or dark): never touched.
    assert!(!wants_dark_scheme("true\n", "'prefer-light'\n"));
    assert!(!wants_dark_scheme("true\n", "'prefer-dark'\n"));
    // Locked by an administrator, or not readable: left alone.
    assert!(!wants_dark_scheme("false\n", "'default'\n"));
    assert!(!wants_dark_scheme("", ""));
    assert!(!wants_dark_scheme("true\n", "No such schema\n"));
}
