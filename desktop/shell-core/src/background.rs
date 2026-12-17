//! What apps keep running in the background, for the menu bar: the pure
//! half (no D-Bus, no GTK; tests run on any host).
//!
//! Two kinds of item, both from outside programs, so everything here is
//! strict about what it takes:
//!
//! - **Now playing** (MPRIS): [`choose_player`] picks the one player the bar
//!   shows (playing beats paused, the one that started most recently wins,
//!   stopped ones have no item) and [`media_view`] makes the page's view of it.
//! - **Tray icons** (StatusNotifierItem): [`tray_item`] reads one item's
//!   properties, [`pixmap_png`] draws a bounded pixmap as a PNG, and
//!   [`menu_rows`] flattens an item's dbusmenu layout into plain rows.
//!
//! The limits are constants (`MAX_*`), asserted in tests. Every text is cut
//! and cleaned by [`crate::menubar::plain_text`] (control and bidi
//! characters gone) before it leaves here, and the page only ever shows
//! texts as text nodes: a label with `<b>` in it shows `<b>`.

use std::collections::HashMap;

use pikko_bridge::{MediaState, MediaView, TrayMenuRow};

use crate::menubar::plain_text;

/// Most players looked at (more are ignored).
pub const MAX_PLAYERS: usize = 8;
/// Most tray icons kept (more are ignored; the page's overflow button
/// still lists every one of these).
pub const MAX_TRAY_ITEMS: usize = 16;
/// A track's title or artist, in characters.
pub const MAX_TRACK_TEXT: usize = 80;
/// A player's or a tray item's name, in characters.
pub const MAX_NAME: usize = 40;
/// A tray item's tooltip, in characters.
pub const MAX_TOOLTIP: usize = 120;
/// Most rows of a tray item's menu (headings and separators count).
pub const MAX_MENU_ROWS: usize = 64;
/// How deep submenus go (the root's children are depth 0).
pub const MAX_MENU_DEPTH: u8 = 2;
/// A menu label, in characters.
pub const MAX_MENU_LABEL: usize = 64;
/// The longest side of a pixmap taken, in pixels.
pub const MAX_PIXMAP_SIDE: i32 = 64;
/// Most pixmaps of one item looked at.
pub const MAX_PIXMAPS: usize = 8;
/// A theme icon name's length.
pub const MAX_ICON_NAME: usize = 64;
/// The biggest icon file the host reads from the theme, in bytes.
pub const MAX_ICON_FILE: u64 = 256 * 1024;

// ------------------------------------------------------------------ MPRIS

/// `PlaybackStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayStatus {
    Playing,
    Paused,
    Stopped,
}

impl PlayStatus {
    /// Reads the property's string; anything else is `None`.
    pub fn parse(s: &str) -> Option<PlayStatus> {
        match s {
            "Playing" => Some(PlayStatus::Playing),
            "Paused" => Some(PlayStatus::Paused),
            "Stopped" => Some(PlayStatus::Stopped),
            _ => None,
        }
    }
}

/// One player as read from the session bus, before any cleaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerSnapshot {
    /// Its bus name (`org.mpris.MediaPlayer2.<x>`); names the player to
    /// the host only, never to the page.
    pub bus: String,
    pub status: PlayStatus,
    pub title: String,
    pub artists: Vec<String>,
    /// `Identity` (the player's own name for itself).
    pub identity: String,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_raise: bool,
    /// Whether the player named a desktop entry (so it can be opened).
    pub has_desktop_entry: bool,
    /// From [`Recency`]: bigger is more recent.
    pub seq: u64,
}

/// Which player the bar shows: playing beats paused; among those, the one
/// that started (or appeared) most recently; stopped players have no item.
/// Ties (which only happen for equal `seq`) go to the lower bus name, so
/// the choice never flickers between two. Returns an index into `players`.
pub fn choose_player(players: &[PlayerSnapshot]) -> Option<usize> {
    players
        .iter()
        .enumerate()
        .filter(|(_, p)| p.status != PlayStatus::Stopped)
        .max_by(|(_, a), (_, b)| {
            let rank = |p: &PlayerSnapshot| u8::from(p.status == PlayStatus::Playing);
            rank(a)
                .cmp(&rank(b))
                .then(a.seq.cmp(&b.seq))
                .then(b.bus.cmp(&a.bus))
        })
        .map(|(i, _)| i)
}

/// Remembers when each player last started, so "the most recent one wins".
#[derive(Debug, Default)]
pub struct Recency {
    next: u64,
    seen: HashMap<String, (PlayStatus, u64)>,
}

impl Recency {
    /// Notes `bus`'s status now and returns its recency number. The number
    /// is renewed when the player appears, or starts playing from anything
    /// else; it stays the same while the status stays.
    pub fn update(&mut self, bus: &str, status: PlayStatus) -> u64 {
        let renew = match self.seen.get(bus) {
            None => true,
            Some((was, _)) => *was != PlayStatus::Playing && status == PlayStatus::Playing,
        };
        if renew {
            self.next += 1;
            self.seen.insert(bus.to_owned(), (status, self.next));
        } else if let Some(e) = self.seen.get_mut(bus) {
            e.0 = status;
        }
        self.seen.get(bus).map_or(0, |e| e.1)
    }

    /// A player left the bus.
    pub fn forget(&mut self, bus: &str) {
        self.seen.remove(bus);
    }

    /// Forget every player not in `alive`.
    pub fn retain(&mut self, alive: &[&str]) {
        self.seen.retain(|k, _| alive.contains(&k.as_str()));
    }
}

/// The desktop id a player's `DesktopEntry` names (`firefox` means
/// `firefox.desktop`): plain characters only, so it can only ever be looked
/// up among the installed apps. `None` for anything else.
pub fn desktop_id(entry: &str) -> Option<String> {
    let stem = entry.strip_suffix(".desktop").unwrap_or(entry);
    let ok = !stem.is_empty()
        && stem.len() <= 128
        && !stem.contains("..")
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    ok.then(|| format!("{stem}.desktop"))
}

/// `xesam:artist` (a list of strings), as one line.
pub fn artist_line(artists: &[String]) -> String {
    let names: Vec<String> = artists
        .iter()
        .take(4)
        .map(|a| plain_text(a, MAX_NAME))
        .filter(|a| !a.is_empty())
        .collect();
    plain_text(&names.join(", "), MAX_TRACK_TEXT)
}

/// The page's view of `p`. `app` is the app's display name (from its
/// desktop entry, else `Identity`) and `icon` a host-served picture.
/// `None` for a stopped player.
pub fn media_view(p: &PlayerSnapshot, app: &str, icon: Option<String>) -> Option<MediaView> {
    let state = match p.status {
        PlayStatus::Playing => MediaState::Playing,
        PlayStatus::Paused => MediaState::Paused,
        PlayStatus::Stopped => return None,
    };
    let app = plain_text(app, MAX_NAME);
    let app = if app.is_empty() {
        "Music player".to_owned()
    } else {
        app
    };
    Some(MediaView {
        title: plain_text(&p.title, MAX_TRACK_TEXT),
        artist: artist_line(&p.artists),
        app,
        icon,
        state,
        can_play: p.can_play,
        can_pause: p.can_pause,
        can_next: p.can_next,
        can_previous: p.can_previous,
        can_open: p.can_raise || p.has_desktop_entry,
    })
}

// -------------------------------------------------------------------- SNI

/// A StatusNotifierItem's `Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Passive,
    Active,
    NeedsAttention,
}

impl TrayStatus {
    /// An unknown word is `Active`: the app is running and published an
    /// icon; hiding it for a word we don't know would hide it silently.
    pub fn parse(s: &str) -> TrayStatus {
        match s {
            "Passive" => TrayStatus::Passive,
            "NeedsAttention" => TrayStatus::NeedsAttention,
            _ => TrayStatus::Active,
        }
    }
}

/// One tray item's properties as read from the bus, before any cleaning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawTrayItem {
    pub id: String,
    pub title: String,
    pub status: String,
    pub icon_name: String,
    pub attention_icon_name: String,
    /// `IconPixmap`: (width, height, ARGB32 bytes in network order).
    pub pixmaps: Vec<(i32, i32, Vec<u8>)>,
    pub tooltip_title: String,
    pub tooltip_text: String,
    /// It has a dbusmenu (`Menu` names a path).
    pub has_menu: bool,
}

/// What the page is told about one tray item, plus what the host needs to
/// draw its icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayParsed {
    pub title: String,
    pub tooltip: String,
    pub attention: bool,
    /// A theme icon name that passed [`clean_icon_name`].
    pub icon_name: Option<String>,
    /// The pixmap drawn as PNG (used when there is no theme icon).
    pub icon_png: Option<Vec<u8>>,
    pub has_menu: bool,
}

/// A theme icon name the host may look up: letters, digits, `-`, `_`, `.`
/// and `+` only, not empty, not too long. A path (`/…`), `..` and anything
/// with other characters is refused: the name goes to the icon theme, never
/// to the file system.
pub fn clean_icon_name(name: &str) -> Option<String> {
    let ok = !name.is_empty()
        && name.len() <= MAX_ICON_NAME
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'));
    ok.then(|| name.to_owned())
}

/// Takes the tags out of a tooltip's text (apps send a small HTML subset)
/// and decodes the five entities it uses; what is left is plain text.
pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Reads one item. `None` for a passive one (it stays out of the bar).
pub fn tray_item(raw: &RawTrayItem) -> Option<TrayParsed> {
    let status = TrayStatus::parse(&raw.status);
    if status == TrayStatus::Passive {
        return None;
    }
    let attention = status == TrayStatus::NeedsAttention;
    let named = |s: &str| plain_text(&strip_tags(s), MAX_NAME);
    let title = [&raw.title, &raw.tooltip_title, &raw.id]
        .into_iter()
        .map(|s| named(s))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "App".to_owned());
    let tooltip = {
        let t = plain_text(&strip_tags(&raw.tooltip_title), MAX_TOOLTIP);
        let b = plain_text(&strip_tags(&raw.tooltip_text), MAX_TOOLTIP);
        let both = match (t.is_empty(), b.is_empty()) {
            (false, false) => format!("{t}: {b}"),
            (false, true) => t,
            (true, _) => b,
        };
        plain_text(&both, MAX_TOOLTIP)
    };
    let name = if attention && !raw.attention_icon_name.is_empty() {
        &raw.attention_icon_name
    } else {
        &raw.icon_name
    };
    let icon_name = clean_icon_name(name);
    let icon_png = if icon_name.is_none() {
        pixmap_png(&raw.pixmaps)
    } else {
        None
    };
    Some(TrayParsed {
        title,
        tooltip,
        attention,
        icon_name,
        icon_png,
        has_menu: raw.has_menu,
    })
}

/// The best of `pixmaps` as a PNG: the largest valid one (sides 1 to
/// [`MAX_PIXMAP_SIDE`], exactly `w * h * 4` bytes, not fully transparent).
/// Invalid ones are skipped, never trusted: nothing is read past what the
/// sides say, and only the first [`MAX_PIXMAPS`] are looked at. The bytes
/// are ARGB32 in network byte order (A, R, G, B); the PNG is RGBA.
pub fn pixmap_png(pixmaps: &[(i32, i32, Vec<u8>)]) -> Option<Vec<u8>> {
    let best = pixmaps
        .iter()
        .take(MAX_PIXMAPS)
        .filter(|(w, h, data)| {
            (1..=MAX_PIXMAP_SIDE).contains(w)
                && (1..=MAX_PIXMAP_SIDE).contains(h)
                && data.len() == (*w as usize) * (*h as usize) * 4
                && data.as_chunks::<4>().0.iter().any(|px| px[0] != 0)
        })
        .max_by_key(|(w, h, _)| (*w).max(*h))?;
    let (w, h, data) = best;
    let mut rgba = Vec::with_capacity(data.len());
    for px in data.as_chunks::<4>().0 {
        rgba.extend_from_slice(&[px[1], px[2], px[3], px[0]]);
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, *w as u32, *h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().ok()?;
    writer.write_image_data(&rgba).ok()?;
    writer.finish().ok()?;
    Some(out)
}

/// Where an item that registered as `service` lives: its bus name and
/// object path. `sender` is the caller's own name, used when the service is
/// only a path (the libappindicator way). The forms are `":1.55"` or a
/// well-known name (path `/StatusNotifierItem`), `"name/path"`, and
/// `"/path"` (with `sender`). `None` for anything with odd characters or
/// too long: the names go to the bus and the path to a call, so they are
/// held to what a bus name and an object path are.
pub fn split_registration(sender: &str, service: &str) -> Option<(String, String)> {
    let (bus, path) = if service.starts_with('/') {
        (sender, service)
    } else if let Some(at) = service.find('/') {
        service.split_at(at)
    } else {
        (service, "/StatusNotifierItem")
    };
    let bus_ok = !bus.is_empty()
        && bus.len() <= 255
        && bus
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'));
    let path_ok = path.len() <= 255
        && path.starts_with('/')
        && path.split('/').skip(1).all(|seg| {
            !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
    (bus_ok && path_ok).then(|| (bus.to_owned(), path.to_owned()))
}

// --------------------------------------------------------------- dbusmenu

/// A dbusmenu property's value, the few kinds this reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prop {
    Str(String),
    Bool(bool),
    Int(i64),
}

/// One node of a dbusmenu layout (`GetLayout`'s `(ia{sv}av)`), already
/// taken apart from D-Bus values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawMenuNode {
    pub id: i32,
    pub props: HashMap<String, Prop>,
    pub children: Vec<RawMenuNode>,
}

impl RawMenuNode {
    fn str(&self, key: &str) -> Option<&str> {
        match self.props.get(key) {
            Some(Prop::Str(s)) => Some(s),
            _ => None,
        }
    }
    fn flag(&self, key: &str, default: bool) -> bool {
        match self.props.get(key) {
            Some(Prop::Bool(b)) => *b,
            _ => default,
        }
    }
    fn int(&self, key: &str) -> Option<i64> {
        match self.props.get(key) {
            Some(Prop::Int(i)) => Some(*i),
            _ => None,
        }
    }
}

/// A dbusmenu label without its mnemonic markers: `_` before a letter marks
/// the key, `__` is a real underscore.
pub fn strip_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The rows of a menu, flattened: the root's children in order, a submenu
/// as a heading followed by its rows one level deeper. Hidden items,
/// items with no label, submenus past [`MAX_MENU_DEPTH`] and rows past
/// [`MAX_MENU_ROWS`] are left out; separators at the start, the end and
/// next to each other are dropped.
pub fn menu_rows(root: &RawMenuNode) -> Vec<TrayMenuRow> {
    let mut rows = Vec::new();
    collect(&root.children, 0, &mut rows);
    // Tidy separators.
    let mut tidy: Vec<TrayMenuRow> = Vec::with_capacity(rows.len());
    for r in rows {
        if r.separator && tidy.last().is_none_or(|l| l.separator) {
            continue;
        }
        tidy.push(r);
    }
    while tidy.last().is_some_and(|l| l.separator) {
        tidy.pop();
    }
    tidy
}

fn collect(nodes: &[RawMenuNode], depth: u8, rows: &mut Vec<TrayMenuRow>) {
    for n in nodes {
        if rows.len() >= MAX_MENU_ROWS {
            return;
        }
        if !n.flag("visible", true) {
            continue;
        }
        if n.str("type") == Some("separator") {
            rows.push(TrayMenuRow {
                id: n.id,
                label: String::new(),
                separator: true,
                enabled: false,
                checked: None,
                heading: false,
                depth,
            });
            continue;
        }
        let label = plain_text(
            &strip_mnemonic(n.str("label").unwrap_or("")),
            MAX_MENU_LABEL,
        );
        if label.is_empty() {
            continue;
        }
        let is_submenu = !n.children.is_empty() && depth < MAX_MENU_DEPTH;
        if is_submenu {
            rows.push(TrayMenuRow {
                id: n.id,
                label,
                separator: false,
                enabled: false,
                checked: None,
                heading: true,
                depth,
            });
            collect(&n.children, depth + 1, rows);
            continue;
        }
        let toggle = matches!(n.str("toggle-type"), Some("checkmark" | "radio"));
        rows.push(TrayMenuRow {
            id: n.id,
            label,
            separator: false,
            enabled: n.flag("enabled", true),
            checked: toggle.then(|| n.int("toggle-state") == Some(1)),
            heading: false,
            depth,
        });
    }
}

/// The ids of the rows a click may choose (what the host remembers about
/// the menu it sent).
pub fn clickable_ids(rows: &[TrayMenuRow]) -> Vec<i32> {
    rows.iter()
        .filter(|r| !r.separator && !r.heading && r.enabled)
        .map(|r| r.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(bus: &str, status: PlayStatus, seq: u64) -> PlayerSnapshot {
        PlayerSnapshot {
            bus: bus.to_owned(),
            status,
            title: "T".into(),
            artists: vec!["A".into()],
            identity: "Player".into(),
            can_play: true,
            can_pause: true,
            can_next: true,
            can_previous: true,
            can_raise: false,
            has_desktop_entry: true,
            seq,
        }
    }

    #[test]
    fn playing_beats_paused_whatever_the_recency() {
        let ps = [
            player("a", PlayStatus::Paused, 9),
            player("b", PlayStatus::Playing, 1),
        ];
        assert_eq!(choose_player(&ps), Some(1));
    }

    #[test]
    fn the_most_recent_of_two_playing_wins() {
        let ps = [
            player("a", PlayStatus::Playing, 3),
            player("b", PlayStatus::Playing, 5),
            player("c", PlayStatus::Paused, 9),
        ];
        assert_eq!(choose_player(&ps), Some(1));
    }

    #[test]
    fn stopped_players_have_no_item() {
        let ps = [player("a", PlayStatus::Stopped, 9)];
        assert_eq!(choose_player(&ps), None);
        assert_eq!(choose_player(&[]), None);
        assert!(media_view(&ps[0], "App", None).is_none());
    }

    #[test]
    fn equal_recency_is_decided_by_name_not_by_order() {
        let a = player("a", PlayStatus::Playing, 1);
        let b = player("b", PlayStatus::Playing, 1);
        assert_eq!(choose_player(&[a.clone(), b.clone()]), Some(0));
        assert_eq!(choose_player(&[b, a]), Some(1));
    }

    #[test]
    fn recency_renews_on_start_and_not_on_a_pause() {
        let mut r = Recency::default();
        let a1 = r.update("a", PlayStatus::Playing);
        let b1 = r.update("b", PlayStatus::Playing);
        assert!(b1 > a1);
        // a pauses and b stays: numbers don't change.
        assert_eq!(r.update("a", PlayStatus::Paused), a1);
        assert_eq!(r.update("b", PlayStatus::Playing), b1);
        // a plays again: now the most recent.
        let a2 = r.update("a", PlayStatus::Playing);
        assert!(a2 > b1);
        r.forget("a");
        assert!(r.update("a", PlayStatus::Paused) > a2);
    }

    #[test]
    fn media_view_is_plain_and_short() {
        let mut p = player("a", PlayStatus::Playing, 1);
        p.title = format!("<b>Hi</b>\u{202e}{}", "x".repeat(200));
        p.artists = vec!["A\u{0007}".into(), "B".into()];
        let v = media_view(&p, "My\u{200b}Player", None).unwrap();
        assert!(v.title.starts_with("<b>Hi</b>x"), "{}", v.title);
        assert!(!v.title.contains('\u{202e}'));
        assert!(v.title.chars().count() <= MAX_TRACK_TEXT);
        assert_eq!(v.artist, "A, B");
        assert_eq!(v.app, "MyPlayer");
        assert_eq!(v.state, MediaState::Playing);
        assert!(v.can_open);
    }

    #[test]
    fn media_view_keeps_what_the_player_allows() {
        let mut p = player("a", PlayStatus::Paused, 1);
        p.can_next = false;
        p.can_previous = false;
        p.has_desktop_entry = false;
        let v = media_view(&p, "", None).unwrap();
        assert!(!v.can_next && !v.can_previous && !v.can_open);
        assert_eq!(v.app, "Music player");
        assert_eq!(v.state, MediaState::Paused);
    }

    #[test]
    fn desktop_entries_become_ids_or_nothing() {
        assert_eq!(desktop_id("firefox").as_deref(), Some("firefox.desktop"));
        assert_eq!(
            desktop_id("org.mozilla.firefox.desktop").as_deref(),
            Some("org.mozilla.firefox.desktop")
        );
        for bad in ["", ".desktop", "../x", "a/b", "a b", "é", &"a".repeat(200)] {
            assert_eq!(desktop_id(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn many_artists_are_capped() {
        let a: Vec<String> = (0..50).map(|i| format!("Artist{i}")).collect();
        let line = artist_line(&a);
        assert_eq!(line, "Artist0, Artist1, Artist2, Artist3");
    }

    fn raw(status: &str) -> RawTrayItem {
        RawTrayItem {
            id: "nextcloud".into(),
            title: "Nextcloud".into(),
            status: status.into(),
            icon_name: "nextcloud".into(),
            ..RawTrayItem::default()
        }
    }

    #[test]
    fn registrations_are_split_and_checked() {
        let s = split_registration;
        assert_eq!(
            s(":1.5", "/org/ayatana/NotificationItem/x"),
            Some((":1.5".into(), "/org/ayatana/NotificationItem/x".into()))
        );
        assert_eq!(
            s(":1.5", ":1.9"),
            Some((":1.9".into(), "/StatusNotifierItem".into()))
        );
        assert_eq!(
            s(":1.5", "org.app.Tray"),
            Some(("org.app.Tray".into(), "/StatusNotifierItem".into()))
        );
        assert_eq!(
            s("", ":1.9/StatusNotifierItem"),
            Some((":1.9".into(), "/StatusNotifierItem".into()))
        );
        for bad in [
            "",
            "/",
            "a b",
            "/a b",
            "/a//b",
            "/a/",
            "/a-b",
            &format!("/{}", "a".repeat(300)),
            "a\u{0}b",
        ] {
            assert_eq!(s(":1.5", bad), None, "{bad:?}");
        }
        assert_eq!(s("", "/x"), None);
    }

    #[test]
    fn passive_items_stay_hidden_and_others_show() {
        assert!(tray_item(&raw("Passive")).is_none());
        let a = tray_item(&raw("Active")).unwrap();
        assert!(!a.attention);
        assert_eq!(a.title, "Nextcloud");
        assert_eq!(a.icon_name.as_deref(), Some("nextcloud"));
        let n = tray_item(&raw("NeedsAttention")).unwrap();
        assert!(n.attention);
        // A status we don't know is shown, never hidden.
        assert!(tray_item(&raw("Wibble")).is_some());
    }

    #[test]
    fn needs_attention_prefers_its_own_icon() {
        let mut r = raw("NeedsAttention");
        r.attention_icon_name = "nextcloud-attention".into();
        assert_eq!(
            tray_item(&r).unwrap().icon_name.as_deref(),
            Some("nextcloud-attention")
        );
    }

    #[test]
    fn title_falls_back_to_tooltip_then_id() {
        let mut r = raw("Active");
        r.title = "  ".into();
        r.tooltip_title = "Tip".into();
        assert_eq!(tray_item(&r).unwrap().title, "Tip");
        r.tooltip_title.clear();
        assert_eq!(tray_item(&r).unwrap().title, "nextcloud");
        r.id.clear();
        assert_eq!(tray_item(&r).unwrap().title, "App");
    }

    #[test]
    fn tooltips_lose_their_markup_and_length() {
        let mut r = raw("Active");
        r.tooltip_title = "Sync".into();
        r.tooltip_text = format!(
            "<b>All</b> done &amp; <script>x</script>{}",
            "y".repeat(500)
        );
        let t = tray_item(&r).unwrap().tooltip;
        assert!(t.starts_with("Sync: All done & x"), "{t}");
        assert!(!t.contains('<'));
        assert!(t.chars().count() <= MAX_TOOLTIP);
    }

    #[test]
    fn icon_names_are_theme_names_only() {
        assert_eq!(
            clean_icon_name("org.gnome.Foo-symbolic").as_deref(),
            Some("org.gnome.Foo-symbolic")
        );
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/b",
            "a b",
            "a\u{0}b",
            "é",
            &"a".repeat(65),
        ] {
            assert_eq!(clean_icon_name(bad), None, "{bad:?}");
        }
        // A bad icon name falls back to the pixmap, never to a path.
        let mut r = raw("Active");
        r.icon_name = "/home/me/icon.png".into();
        r.pixmaps = vec![(1, 1, vec![255, 10, 20, 30])];
        let p = tray_item(&r).unwrap();
        assert!(p.icon_name.is_none());
        assert!(p.icon_png.is_some());
    }

    #[test]
    fn the_pixmap_is_checked_and_drawn() {
        // 2x2, ARGB.
        let px = vec![255, 1, 2, 3, 255, 4, 5, 6, 0, 0, 0, 0, 128, 7, 8, 9];
        let png = pixmap_png(&[(2, 2, px)]).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let dec = png::Decoder::new(std::io::Cursor::new(&png));
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (2, 2));
        // Converted from ARGB to RGBA.
        assert_eq!(&buf[..4], &[1, 2, 3, 255]);
        assert_eq!(&buf[12..16], &[7, 8, 9, 128]);
    }

    #[test]
    fn pixmaps_with_wrong_sizes_are_refused() {
        let ok = |w: i32, h: i32| vec![255u8; (w.max(0) as usize) * (h.max(0) as usize) * 4];
        assert!(pixmap_png(&[(0, 4, vec![])]).is_none());
        assert!(pixmap_png(&[(-2, 2, vec![255; 16])]).is_none());
        // Wrong length for the sides, in both directions.
        assert!(pixmap_png(&[(4, 4, vec![255; 63])]).is_none());
        assert!(pixmap_png(&[(4, 4, vec![255; 65])]).is_none());
        // Too big: 65 px, and a claim of 2^31 pixels with a few bytes.
        assert!(pixmap_png(&[(65, 1, ok(65, 1))]).is_none());
        assert!(pixmap_png(&[(i32::MAX, i32::MAX, vec![255; 16])]).is_none());
        // Fully transparent shows nothing.
        assert!(pixmap_png(&[(2, 2, vec![0; 16])]).is_none());
        // The right size works.
        assert!(pixmap_png(&[(64, 64, ok(64, 64))]).is_some());
    }

    #[test]
    fn the_largest_valid_pixmap_wins_and_bad_ones_are_skipped() {
        let big_bad = (100, 100, vec![255; 100 * 100 * 4]);
        let small = (16, 16, vec![255; 16 * 16 * 4]);
        let mid = (32, 32, vec![255; 32 * 32 * 4]);
        let png = pixmap_png(&[big_bad, small, mid]).unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(&png))
            .read_info()
            .unwrap();
        assert_eq!(r.info().width, 32);
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut buf).unwrap();
    }

    #[test]
    fn only_the_first_few_pixmaps_are_looked_at() {
        let mut v: Vec<(i32, i32, Vec<u8>)> = (0..MAX_PIXMAPS).map(|_| (0, 0, vec![])).collect();
        v.push((2, 2, vec![255; 16]));
        assert!(pixmap_png(&v).is_none());
    }

    fn node(id: i32, props: &[(&str, Prop)], children: Vec<RawMenuNode>) -> RawMenuNode {
        RawMenuNode {
            id,
            props: props
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            children,
        }
    }
    fn label(id: i32, text: &str) -> RawMenuNode {
        node(id, &[("label", Prop::Str(text.into()))], vec![])
    }
    fn sep(id: i32) -> RawMenuNode {
        node(id, &[("type", Prop::Str("separator".into()))], vec![])
    }

    #[test]
    fn mnemonics_come_out_and_double_underscores_stay() {
        assert_eq!(strip_mnemonic("_Open"), "Open");
        assert_eq!(strip_mnemonic("Sn__ake _Case"), "Sn_ake Case");
        assert_eq!(strip_mnemonic("Trailing_"), "Trailing");
        assert_eq!(strip_mnemonic("a___b"), "a_b");
    }

    #[test]
    fn a_menu_is_flattened_to_plain_rows() {
        let root = node(
            0,
            &[],
            vec![
                label(1, "_Open <b>Nextcloud</b>"),
                sep(2),
                node(
                    3,
                    &[
                        ("label", Prop::Str("Pause syncing".into())),
                        ("toggle-type", Prop::Str("checkmark".into())),
                        ("toggle-state", Prop::Int(1)),
                    ],
                    vec![],
                ),
                node(
                    4,
                    &[
                        ("label", Prop::Str("Quit".into())),
                        ("enabled", Prop::Bool(false)),
                    ],
                    vec![],
                ),
                node(
                    5,
                    &[("label", Prop::Str("More".into()))],
                    vec![label(6, "Inner")],
                ),
                node(
                    7,
                    &[
                        ("label", Prop::Str("Hidden".into())),
                        ("visible", Prop::Bool(false)),
                    ],
                    vec![],
                ),
                node(8, &[], vec![]),
            ],
        );
        let rows = menu_rows(&root);
        #[allow(clippy::type_complexity)]
        let shape: Vec<(i32, &str, bool, bool, Option<bool>, bool, u8)> = rows
            .iter()
            .map(|r| {
                (
                    r.id,
                    r.label.as_str(),
                    r.separator,
                    r.enabled,
                    r.checked,
                    r.heading,
                    r.depth,
                )
            })
            .collect();
        assert_eq!(
            shape,
            vec![
                (1, "Open <b>Nextcloud</b>", false, true, None, false, 0),
                (2, "", true, false, None, false, 0),
                (3, "Pause syncing", false, true, Some(true), false, 0),
                (4, "Quit", false, false, None, false, 0),
                (5, "More", false, false, None, true, 0),
                (6, "Inner", false, true, None, false, 1),
            ]
        );
        assert_eq!(clickable_ids(&rows), vec![1, 3, 6]);
    }

    #[test]
    fn separators_are_tidied() {
        let root = node(
            0,
            &[],
            vec![
                sep(1),
                sep(2),
                label(3, "A"),
                sep(4),
                sep(5),
                label(6, "B"),
                sep(7),
            ],
        );
        let ids: Vec<i32> = menu_rows(&root).iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![3, 4, 6]);
    }

    #[test]
    fn a_toggle_that_is_off_or_unknown_is_unchecked() {
        let mk = |state: Option<i64>| {
            let mut props = vec![
                ("label", Prop::Str("X".into())),
                ("toggle-type", Prop::Str("radio".into())),
            ];
            if let Some(s) = state {
                props.push(("toggle-state", Prop::Int(s)));
            }
            menu_rows(&node(0, &[], vec![node(1, &props, vec![])]))[0].checked
        };
        assert_eq!(mk(Some(0)), Some(false));
        assert_eq!(mk(Some(-1)), Some(false));
        assert_eq!(mk(None), Some(false));
    }

    #[test]
    fn menu_limits_hold() {
        // Too many rows.
        let many: Vec<RawMenuNode> = (0..500).map(|i| label(i, "x")).collect();
        assert_eq!(menu_rows(&node(0, &[], many)).len(), MAX_MENU_ROWS);
        // Too deep: depth 0, 1, 2 show; the deepest submenu's own children
        // are plain items, and nothing is read past that.
        let mut deep = label(100, "leaf");
        for i in (0..10).rev() {
            deep = node(i, &[("label", Prop::Str(format!("L{i}")))], vec![deep]);
        }
        let rows = menu_rows(&node(0, &[], vec![deep]));
        assert!(rows.iter().all(|r| r.depth <= MAX_MENU_DEPTH), "{rows:?}");
        assert!(rows.len() <= 10);
        // A long label is cut.
        let long = menu_rows(&node(0, &[], vec![label(1, &"w".repeat(1000))]));
        assert!(long[0].label.chars().count() <= MAX_MENU_LABEL);
    }

    #[test]
    fn labels_are_text_with_the_control_characters_gone() {
        let rows = menu_rows(&node(
            0,
            &[],
            vec![label(1, "a\u{202e}b\nc<img src=x onerror=alert(1)>")],
        ));
        assert_eq!(rows[0].label, "abc<img src=x onerror=alert(1)>");
    }

    #[test]
    fn clickable_ids_leave_out_what_cannot_be_chosen() {
        let rows = menu_rows(&node(
            0,
            &[],
            vec![
                label(1, "A"),
                node(
                    2,
                    &[
                        ("label", Prop::Str("B".into())),
                        ("enabled", Prop::Bool(false)),
                    ],
                    vec![],
                ),
                sep(3),
                label(4, "C"),
            ],
        ));
        assert_eq!(clickable_ids(&rows), vec![1, 4]);
    }
}
