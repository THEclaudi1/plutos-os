//! What an app can do, in plain words.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Notice,
    Strong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionLine {
    pub words: String,
    pub level: Level,
}

pub enum Metadata<'a> {
    /// A `[Context]` block (and optionally `[Session Bus Policy]`) from a Flatpak metadata file.
    Flatpak(&'a str),
    Snap {
        classic: bool,
        plugs: &'a [String],
    },
    Apt,
}

const NOT_SANDBOXED: &str = "Not sandboxed: can see and change anything you can";

fn line(words: &str, level: Level) -> PermissionLine {
    PermissionLine {
        words: words.to_string(),
        level,
    }
}

pub fn permissions_in_words(m: &Metadata) -> Vec<PermissionLine> {
    match m {
        Metadata::Apt => vec![line(NOT_SANDBOXED, Level::Strong)],
        Metadata::Snap { classic: true, .. } => vec![line(NOT_SANDBOXED, Level::Strong)],
        Metadata::Snap {
            classic: false,
            plugs,
        } => {
            let has = |p: &str| plugs.iter().any(|x| x == p);
            let mut out = Vec::new();
            if has("home") {
                out.push(line(
                    "Can see and change the files in your Home folder",
                    Level::Notice,
                ));
            }
            if has("removable-media") {
                out.push(line(
                    "Can see and change files on USB drives and other disks",
                    Level::Notice,
                ));
            }
            if has("network") {
                out.push(line("Can use the internet", Level::Info));
            }
            if has("camera") {
                out.push(line("Can use your camera", Level::Notice));
            }
            if has("audio-record") {
                out.push(line("Can use your microphone", Level::Notice));
            }
            out
        }
        Metadata::Flatpak(block) => flatpak(block),
    }
}

fn flatpak(block: &str) -> Vec<PermissionLine> {
    let mut section = String::from("Context"); // lines before any header count as Context
    let mut fs: Vec<String> = Vec::new();
    let mut shared: Vec<String> = Vec::new();
    let mut devices: Vec<String> = Vec::new();
    let mut sockets: Vec<String> = Vec::new();
    let mut flatpak_talk = false;

    for raw in block.lines() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(h) = l.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            section = h.to_string();
            continue;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        let items = || {
            v.split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        match (section.as_str(), k) {
            ("Context", "filesystem" | "filesystems") => {
                // "home:rw" -> "home"; "!host" is a denial and counts for nothing
                fs.extend(
                    items()
                        .filter(|s| !s.starts_with('!'))
                        .map(|s| s.split(':').next().unwrap_or("").to_string()),
                );
            }
            ("Context", "shared") => shared.extend(items()),
            ("Context", "devices") => devices.extend(items()),
            ("Context", "sockets") => sockets.extend(items()),
            ("Context" | "Session Bus Policy", "talk-name") => {
                flatpak_talk |= items().any(|s| s == "org.freedesktop.Flatpak");
            }
            ("Session Bus Policy", "org.freedesktop.Flatpak") => {
                flatpak_talk |= matches!(v, "talk" | "own");
            }
            _ => {}
        }
    }

    let mut out = Vec::new();
    if fs.iter().any(|s| s == "home" || s == "host") {
        out.push(line("Can see and change all your files", Level::Strong));
    }
    if fs.iter().any(|s| s == "xdg-download") {
        out.push(line(
            "Can see and change your Downloads folder",
            Level::Notice,
        ));
    }
    if shared.iter().any(|s| s == "network") {
        out.push(line("Can use the internet", Level::Info));
    }
    if devices.iter().any(|s| s == "all") {
        out.push(line(
            "Can use your camera, microphone and other devices",
            Level::Notice,
        ));
    }
    if sockets.iter().any(|s| s == "x11") && !sockets.iter().any(|s| s == "fallback-x11") {
        out.push(line(
            "Uses an older display system that lets it see other windows",
            Level::Strong,
        ));
    }
    if flatpak_talk {
        out.push(line("Can run programs outside its sandbox", Level::Strong));
    }
    out
}
