//! The session's environment and its files in `$XDG_RUNTIME_DIR`.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use pikko_shell_core::layout::{XkbLayout, xkb_from_gnome_sources};

/// The systemd user target `pikko-session-start` starts and stops.
pub const SESSION_TARGET: &str = "pikko-session.target";

/// The compositor `pikko-session` starts, by absolute path (no PATH
/// lookup). Its name stays `labwc`: pikko-labwc (SP2) keeps it (ruling
/// P12), and the shell's LABWC_PID check reads it.
pub const LABWC_BIN: &str = "/usr/bin/labwc";

/// Where labwc's config lives, and the startup command labwc runs.
/// Where `pikko-session` leaves a `started-<uid>` marker while a session runs
/// (a tmpfs, so a power cut clears it). The greeter reads it to show the crash
/// notice once; the folder is made by the greeter package (1777), never here.
pub const GREETER_RUN_DIR: &str = "/run/pikko-greeter";

/// The marker file for `uid` in `dir`.
pub fn greeter_marker(dir: &Path, uid: u32) -> PathBuf {
    dir.join(format!("started-{uid}"))
}

pub const LABWC_CONFIG_DIR: &str = "/usr/share/pikko/labwc";
pub const SESSION_START: &str = "/usr/libexec/pikko/pikko-session-start";

/// What `pikko-session` sets before it starts labwc: Pikko's desktop names,
/// toolkit hints for Wayland, and the keyboard layout from GNOME's setting
/// (when one was read).
pub fn session_env(xkb: Option<&XkbLayout>) -> Vec<(String, String)> {
    session_env_with(xkb, None, fcitx5_installed())
}

/// [`session_env`] with the person's GNOME `xkb-options` text (the output of
/// `gsettings get org.gnome.desktop.input-sources xkb-options`) and whether
/// fcitx5 is installed, both given.
pub fn session_env_with(
    xkb: Option<&XkbLayout>,
    gnome_options: Option<&str>,
    fcitx5: bool,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = [
        ("XDG_CURRENT_DESKTOP", "Pikko:wlroots"),
        ("XDG_SESSION_DESKTOP", "pikko"),
        ("MOZ_ENABLE_WAYLAND", "1"),
        ("QT_QPA_PLATFORM", "wayland;xcb"),
        ("ELECTRON_OZONE_PLATFORM_HINT", "auto"),
        // Typing by sound (fcitx5, Settings, Language & region). Harmless
        // when fcitx5 is absent: toolkits fall back to plain keyboard input.
        // fcitx5 runs on the apps' restricted socket (pikko-fcitx5.service),
        // where the compositor's input-method protocol is not offered, so it
        // reaches apps through its toolkit modules: Qt and XWayland apps
        // here, GTK (and so WebKit) apps through GTK_IM_MODULE below.
        ("XMODIFIERS", "@im=fcitx"),
        ("QT_IM_MODULE", "fcitx"),
        // labwc on DRM otherwise pushes its own environment (the real
        // WAYLAND_DISPLAY) into systemd and D-Bus activation itself, racing
        // pikko-session-start's import and handing every activated app the
        // real socket. pikko-session-start does the import instead.
        ("LABWC_UPDATE_ACTIVATION_ENV", "false"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    // GTK 4 on Wayland uses the compositor's text-input protocol by itself
    // and must be left alone unless fcitx5's GTK module is there to take
    // over: forcing a module that is not installed would only cost the
    // plain input path.
    if fcitx5 {
        env.push(("GTK_IM_MODULE".into(), "fcitx".into()));
    }
    if let Some(xkb) = xkb {
        env.push(("XKB_DEFAULT_LAYOUT".into(), xkb.layouts.clone()));
        env.push(("XKB_DEFAULT_VARIANT".into(), xkb.variants.clone()));
        if let Some(options) = xkb_options(xkb, gnome_options) {
            env.push(("XKB_DEFAULT_OPTIONS".into(), options));
        }
    }
    env
}

/// `xkb` with layout number `first` moved to the front, the others after it
/// in their order (`us,in,ara` with 1 is `in,ara,us`), variants alongside.
/// Used to make the layout the person clicked in the menu bar the compositor's
/// first (the one it starts in); `first` past the end leaves it as it is.
pub fn rotated(xkb: &XkbLayout, first: usize) -> XkbLayout {
    let rotate = |text: &str| {
        let mut parts: Vec<&str> = text.split(',').collect();
        if first > 0 && first < parts.len() {
            parts.rotate_left(first);
        }
        parts.join(",")
    };
    let n = xkb.layouts.split(',').count();
    if first == 0 || first >= n || xkb.variants.split(',').count() != n {
        return xkb.clone();
    }
    XkbLayout {
        layouts: rotate(&xkb.layouts),
        variants: rotate(&xkb.variants),
    }
}

/// The XKB option that switches layouts from the keyboard: Alt+Shift, as
/// Windows does. Super+Space is the command bar's.
pub const LAYOUT_SWITCH_OPTION: &str = "grp:alt_shift_toggle";

const FCITX5_BIN: &str = "/usr/bin/fcitx5";

/// Whether fcitx5 is installed (the input methods of Settings, Language &
/// region need it).
pub fn fcitx5_installed() -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(FCITX5_BIN)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// `XKB_DEFAULT_OPTIONS` for `xkb`: the person's own GNOME `xkb-options`
/// (names with anything but letters, digits and `_ : - ( )` are dropped),
/// plus [`LAYOUT_SWITCH_OPTION`] when there is more than one layout and they
/// chose no group-switch key of their own (`grp:`). `None` when that leaves
/// nothing, so labwc keeps its default.
pub fn xkb_options(xkb: &XkbLayout, gnome_options: Option<&str>) -> Option<String> {
    let mut options: Vec<String> = Vec::new();
    let mut quoted = gnome_options.unwrap_or("").split(['\'', '"']);
    // Odd pieces of the split are the quoted ones.
    quoted.next();
    for piece in quoted.step_by(2) {
        let ok = !piece.is_empty()
            && piece
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-' | '(' | ')'));
        if ok && !options.iter().any(|o| o == piece) {
            options.push(piece.to_string());
        }
    }
    let several = xkb.layouts.contains(',');
    if several && !options.iter().any(|o| o.starts_with("grp:")) {
        options.push(LAYOUT_SWITCH_OPTION.to_string());
    }
    (!options.is_empty()).then(|| options.join(","))
}

/// GNOME's keyboard options as `gsettings` prints them, or `None` when
/// gsettings is missing or fails.
pub fn gnome_xkb_options_text() -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.input-sources", "xkb-options"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// GNOME's input sources as `gsettings` prints them (fixed argv), or `None`
/// when gsettings is missing or fails.
pub fn gnome_input_sources() -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.input-sources", "sources"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

const GSETTINGS: &str = "/usr/bin/gsettings";
const INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";

/// Whether Pikko may set the dark colour scheme: the key is writable (not
/// locked) and still at its default, `'default'`, so the user never chose
/// one. Both arguments are `gsettings writable` and `gsettings get` output.
/// (A user who picked "default" explicitly looks the same as one who never
/// chose; that is how the brief defines it.)
pub fn wants_dark_scheme(writable: &str, current: &str) -> bool {
    writable.trim() == "true" && current.trim() == "'default'"
}

/// Sets `color-scheme` to `prefer-dark` for GTK and libadwaita apps unless
/// the user has chosen one. Fixed argv, no shell. Returns whether it set it.
pub fn set_default_dark_scheme() -> io::Result<bool> {
    let run = |args: &[&str]| -> io::Result<String> {
        let mut child = Command::new(GSETTINGS)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // A hung settings daemon must not hold up the session: 3 s.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let status = loop {
            if let Some(st) = child.try_wait()? {
                break st;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::other(format!("gsettings {} timed out", args[0])));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let out = child.wait_with_output()?;
        if !status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(io::Error::other(format!(
                "gsettings {} failed: {}",
                args[0],
                err.trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let writable = run(&["writable", INTERFACE_SCHEMA, "color-scheme"])?;
    let current = run(&["get", INTERFACE_SCHEMA, "color-scheme"])?;
    if !wants_dark_scheme(&writable, &current) {
        return Ok(false);
    }
    run(&["set", INTERFACE_SCHEMA, "color-scheme", "prefer-dark"])?;
    Ok(true)
}

/// The keyboard layout from GNOME's setting, if any.
pub fn gnome_xkb_layout() -> Option<XkbLayout> {
    xkb_from_gnome_sources(&gnome_input_sources()?)
}

/// `$XDG_RUNTIME_DIR/pikko`: trusted.env and the apps' socket.
pub fn pikko_dir(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("pikko")
}

/// `$XDG_RUNTIME_DIR/pikko-wl`: where `pikko-labwc` puts the real socket
/// (exported to labwc as `PIKKO_WL_DIR`; stock labwc ignores it).
pub fn wl_dir(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("pikko-wl")
}

/// The names the apps' socket may take, in order: `wayland-1`,
/// `wayland-2`, … in the runtime folder (strictly confined snaps may open
/// only `$XDG_RUNTIME_DIR/wayland-[0-9]*`), skipping the real socket's path.
pub fn apps_socket_candidates<'a>(
    runtime_dir: &'a Path,
    real_display: &'a Path,
) -> impl Iterator<Item = String> + 'a {
    (1..=MAX_APPS_SOCKET)
        .map(|n| format!("wayland-{n}"))
        .filter(move |name| runtime_dir.join(name) != real_display)
}

/// The highest `wayland-<N>` tried for the apps' socket.
pub const MAX_APPS_SOCKET: u32 = 32;

/// `$XDG_RUNTIME_DIR/pikko/trusted.env`: the real display, read only by
/// trusted units through `EnvironmentFile=`.
pub fn trusted_env_path(runtime_dir: &Path) -> PathBuf {
    pikko_dir(runtime_dir).join("trusted.env")
}

/// `$XDG_RUNTIME_DIR/pikko/apps.env`: `WAYLAND_DISPLAY=wayland-<N>`, the
/// apps' restricted socket. `pikko-shellctl open-terminal` reads it so the
/// terminal it starts (with the shell dead) never gets the real socket.
pub fn apps_env_path(runtime_dir: &Path) -> PathBuf {
    pikko_dir(runtime_dir).join("apps.env")
}

/// Where the real socket is for a `WAYLAND_DISPLAY` value: an absolute
/// path is used as it is (pikko-labwc), a name is looked up in the runtime
/// folder (stock labwc), as libwayland does.
pub fn real_display_path(wayland_display: &str, runtime_dir: &Path) -> Option<PathBuf> {
    if wayland_display.is_empty() {
        return None;
    }
    let p = Path::new(wayland_display);
    if p.is_absolute() {
        Some(p.to_path_buf())
    } else {
        Some(runtime_dir.join(p))
    }
}

/// trusted.env's text: `WAYLAND_DISPLAY=<value as labwc gave it>`. A name
/// or an absolute path both work for the reader (libwayland resolves a
/// name against its own `XDG_RUNTIME_DIR`, which a user unit has).
/// Refuses values systemd's `EnvironmentFile=` would read differently
/// (line breaks, quotes, backslashes, leading space) or a NUL.
pub fn trusted_env_contents(wayland_display: &str) -> Option<String> {
    let ok = !wayland_display.is_empty()
        && !wayland_display.starts_with(char::is_whitespace)
        && !wayland_display
            .chars()
            .any(|c| c.is_control() || c == '"' || c == '\'' || c == '\\');
    ok.then(|| format!("WAYLAND_DISPLAY={wayland_display}\n"))
}

/// Every name `pikko-session-start` may import, in import order. The
/// session's end (and pikko-session's backstop) unsets all of them.
pub const IMPORTED_NAMES: [&str; 11] = [
    "WAYLAND_DISPLAY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_ID",
    "DISPLAY",
    "XDG_SESSION_TYPE",
    "XDG_SESSION_DESKTOP",
    "XCURSOR_THEME",
    "XCURSOR_SIZE",
    // So apps started from the dock or the launcher can use fcitx5.
    "XMODIFIERS",
    "QT_IM_MODULE",
    "GTK_IM_MODULE",
];

/// What `pikko-session-start` imports into systemd and D-Bus activation:
/// `WAYLAND_DISPLAY` set to the apps' socket name, then the other
/// [`IMPORTED_NAMES`] from `get`, each only when set and not empty. Nothing
/// else from the session's environment goes in.
pub fn imported_env(
    apps_socket_name: &str,
    get: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut env = vec![("WAYLAND_DISPLAY".to_string(), apps_socket_name.to_string())];
    for key in &IMPORTED_NAMES[1..] {
        if let Some(v) = get(key).filter(|v| !v.is_empty()) {
            env.push((key.to_string(), v));
        }
    }
    env
}

/// Makes DIR a folder only this user can open (0700). An existing folder is
/// kept if it is a real folder owned by this user; its mode is set to 0700.
/// A symlink, a file, or another owner's folder is an error.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(dir)?;
            if !meta.file_type().is_dir() {
                return Err(io::Error::other(format!(
                    "{} is not a folder",
                    dir.display()
                )));
            }
            // SAFETY: getuid has no preconditions and cannot fail.
            if meta.uid() != unsafe { libc::getuid() } {
                return Err(io::Error::other(format!(
                    "{} belongs to another user",
                    dir.display()
                )));
            }
        }
        Err(e) => return Err(e),
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Writes FILE with mode 0600 through a temporary file and a rename, so a
/// reader never sees half of it.
pub fn write_private_file(file: &Path, contents: &str) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = file.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(contents.as_bytes())?;
    f.sync_all()?;
    fs::rename(&tmp, file)
}
