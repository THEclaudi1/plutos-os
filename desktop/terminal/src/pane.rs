//! One pane: a `vte4::Terminal` and its shell.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib, pango};
use pikko_apps_core::term::ask::{parse_ask, validate_suggestion};
use pikko_apps_core::term::profiles::Profile;
use pikko_apps_core::term::spawn;
use vte4::prelude::*;

use crate::app::{Ctx, resolve_shell};
use crate::ask::{self, Outcome};
use crate::danger_bar::{BarAction, BarKind, DangerBar};
use crate::fix_card::FixCard;
use crate::input_bar::{self, InputBar, InputMode};
use crate::integration::{Channel, LINE_REPORT_KEYS};
use crate::marks_ui::{MarkState, Phase};
use crate::paste::paste_warning;
use crate::suggest_card::SuggestCard;

/// How long the Enter guard waits for the shell's `line` event.
const GUARD_WAIT: std::time::Duration = std::time::Duration::from_millis(500);
const GUARD_MAX_BYTES: usize = 2900;
const SCROLLBACK_LINES: i64 = 10_000;
pub const ZOOM_MIN: f64 = 0.5;
pub const ZOOM_MAX: f64 = 4.0;

// PCRE2 compile flags VTE's regexes take (VTE_REGEX_FLAGS_DEFAULT, plus caseless).
const PCRE2_CASELESS: u32 = 0x0000_0008;
const PCRE2_MULTILINE: u32 = 0x0000_0400;
const PCRE2_UTF: u32 = 0x0008_0000;
const PCRE2_NO_UTF_CHECK: u32 = 0x4000_0000;
const REGEX_FLAGS: u32 = PCRE2_UTF | PCRE2_NO_UTF_CHECK | PCRE2_MULTILINE;

const URL_PATTERN: &str = r#"https?://[^\s<>"'`\\^{}|]+[^\s<>"'`\\^{}|.,;:!?)\]]"#;

/// Gives the other panes of a tab (broadcast typing).
pub type PeerList = Box<dyn Fn() -> Vec<Rc<Pane>>>;

pub struct Pane {
    /// What the tab places in its tree: the terminal now, bars under it later.
    pub root: gtk4::Box,
    pub term: vte4::Terminal,
    pub(crate) ctx: Rc<Ctx>,
    /// This pane, as a weak handle for widgets made later (the block headers).
    pub(crate) me: RefCell<std::rc::Weak<Pane>>,
    profile_id: String,
    pid: Cell<i32>,
    integration: Cell<bool>,
    /// The FIFO the shell integration reports through (dropped with the pane).
    channel: RefCell<Option<Channel>>,
    /// Prompt marks, the gutter and the integration's other state.
    pub marks: MarkState,
    /// The warning bar under the pane (typed lines and held pastes).
    pub bar: Rc<DangerBar>,
    /// The card under the pane for a `#` ask (suggest only, never run).
    pub card: Rc<SuggestCard>,
    /// The card under a failed command (only while the assistant is on).
    pub fix: Rc<FixCard>,
    /// The strip with the folder and branch chips and the Command / Ask switch.
    pub input: Rc<InputBar>,
    /// Which ask the card is waiting for; an older answer is dropped.
    ask_gen: Cell<u32>,
    /// True while the Enter guard waits for the shell's `line` event.
    guard_waiting: Cell<bool>,
    guard_gen: Cell<u32>,
    /// The other panes of this tab while broadcast is on, else none. Set by the tab.
    pub peers: RefCell<Option<PeerList>>,
    url_tag: Cell<i32>,
    zoom: Cell<f64>,
    // Kept so a pane never outlives what it must tell: set by the tab.
    pub on_exit: RefCell<Option<Box<dyn Fn()>>>,
}

/// Only plain `http` and `https` addresses open (nothing else, ever).
pub fn link_allowed(uri: &str) -> bool {
    if uri.len() > 2048 || uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let lower = uri.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    matches!(rest, Some(r) if !r.is_empty() && !r.starts_with('/'))
}

/// A regular expression matching `text` literally.
pub fn escape_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if "\\.^$|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The folder an OSC 7 URI (`file://host/path`) names.
pub fn dir_from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let decoded = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    Some(PathBuf::from(decoded.into_owned()))
}

impl Pane {
    pub fn new(ctx: &Rc<Ctx>, profile: &Profile, cwd: Option<&str>, zoom: f64) -> Rc<Pane> {
        let term = vte4::Terminal::new();
        term.set_hexpand(true);
        term.set_vexpand(true);
        term.set_scrollback_lines(SCROLLBACK_LINES);
        term.set_allow_hyperlink(true);
        term.set_enable_bidi(true);
        term.set_enable_shaping(true);
        term.set_cursor_blink_mode(vte4::CursorBlinkMode::System);
        term.set_audible_bell(false);
        term.set_scroll_on_keystroke(true);
        // Sixel only when this libvte says it has it; otherwise say nothing.
        // SAFETY: a plain C function with no arguments.
        let flags = unsafe { vte4::ffi::vte_get_feature_flags() };
        if flags & vte4::ffi::VTE_FEATURE_FLAG_SIXEL != 0 {
            term.set_enable_sixel(true);
        }
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.set_hexpand(true);
        root.set_vexpand(true);
        let marks = MarkState::new();
        let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        body.set_hexpand(true);
        body.set_vexpand(true);
        input_bar::install_css();
        body.append(&marks.spacer);
        body.append(&term);
        // Blocks are drawn over the terminal by a layer that never takes a click or a key,
        // the selected block's actions have a row of their own.
        let overlay = gtk4::Overlay::new();
        overlay.set_child(Some(&body));
        overlay.add_overlay(&marks.layer);
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        root.append(&overlay);
        let fix = FixCard::new();
        root.append(&fix.root);
        let card = SuggestCard::new();
        root.append(&card.root);
        let bar = DangerBar::new();
        root.append(&bar.root);
        // The block actions sit in their own row, so they never cover another block.
        root.append(&marks.toolbar);
        let input = InputBar::new();
        root.append(&input.root);
        root.append(&marks.footer);
        {
            let term = term.clone();
            card.set_on_close(move || {
                term.grab_focus();
            });
        }

        let pane = Rc::new(Pane {
            root,
            term,
            ctx: ctx.clone(),
            me: RefCell::new(std::rc::Weak::new()),
            profile_id: profile.id.clone(),
            pid: Cell::new(0),
            integration: Cell::new(false),
            channel: RefCell::new(None),
            marks,
            bar,
            card,
            fix,
            input,
            ask_gen: Cell::new(0),
            guard_waiting: Cell::new(false),
            guard_gen: Cell::new(0),
            peers: RefCell::new(None),
            url_tag: Cell::new(-1),
            zoom: Cell::new(zoom.clamp(ZOOM_MIN, ZOOM_MAX)),
            on_exit: RefCell::new(None),
        });
        *pane.me.borrow_mut() = Rc::downgrade(&pane);
        pane.apply_look();
        pane.wire_links();
        pane.wire_copy_on_select();
        pane.wire_exit();
        pane.wire_guard();
        pane.spawn(profile, cwd);
        pane.wire_marks(pane.integration.get());
        pane
    }

    pub fn profile_id(&self) -> &str {
        &self.profile_id
    }

    fn profile(&self) -> Profile {
        self.ctx.profile(Some(&self.profile_id))
    }

    /// Font, size, colours and zoom from the profile and the system.
    pub fn apply_look(&self) {
        let p = self.profile();
        let size = p.size.clamp(6, 72);
        let font = if p.font.trim().is_empty() {
            "IBM Plex Mono"
        } else {
            p.font.trim()
        };
        // "Monospace" is the fallback family: if the named font is missing, VTE still gets a
        // fixed-width one (a proportional fallback makes the cells as wide as its widest letter).
        self.term
            .set_font(Some(&pango::FontDescription::from_string(&format!(
                "{font}, Monospace {size}"
            ))));
        self.term.set_font_scale(self.zoom.get());
        let pal = self.ctx.system.palette(p.scheme);
        let colors: Vec<&gdk::RGBA> = pal.colors.iter().collect();
        self.term.set_colors(Some(&pal.fg), Some(&pal.bg), &colors);
        self.marks.bg.set((
            f64::from(pal.bg.red()),
            f64::from(pal.bg.green()),
            f64::from(pal.bg.blue()),
        ));
    }

    pub fn set_zoom(&self, z: f64) {
        let z = z.clamp(ZOOM_MIN, ZOOM_MAX);
        self.zoom.set(z);
        self.term.set_font_scale(z);
    }

    fn wire_exit(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.term.connect_child_exited(move |_, _| {
            if let Some(p) = weak.upgrade() {
                // The shell is gone: so is its FIFO.
                p.channel.borrow_mut().take();
                if let Some(f) = p.on_exit.borrow().as_ref() {
                    f();
                }
            }
        });
    }

    fn wire_copy_on_select(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.term.connect_selection_changed(move |t| {
            if let Some(p) = weak.upgrade()
                && p.profile().copy_on_select
                && t.has_selection()
            {
                t.copy_clipboard_format(vte4::Format::Text);
            }
        });
    }

    fn wire_links(self: &Rc<Self>) {
        if let Ok(re) = vte4::Regex::for_match(URL_PATTERN, REGEX_FLAGS) {
            let tag = self.term.match_add_regex(&re, 0);
            self.term.match_set_cursor_name(tag, "pointer");
            self.url_tag.set(tag);
        }
        // Ctrl+click opens a link. Capture phase, so VTE's selection does not
        // take the click first.
        let click = gtk4::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |g, _, x, y| {
            if !g
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
            {
                return;
            }
            let Some(p) = weak.upgrade() else { return };
            if let Some(uri) = p.link_at(x, y) {
                g.set_state(gtk4::EventSequenceState::Claimed);
                // The default handler for http/https only.
                let _ = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>);
            }
        });
        self.term.add_controller(click);
    }

    /// The address a Ctrl+click at pixel (x, y) would open: an OSC 8
    /// hyperlink or a plain URL, only when it is `http` or `https`.
    pub fn link_at(&self, x: f64, y: f64) -> Option<String> {
        let uri = match self.term.check_hyperlink_at(x, y) {
            Some(u) => u.to_string(),
            None => self.term.check_match_at(x, y).0?.to_string(),
        };
        link_allowed(&uri).then_some(uri)
    }

    /// The same, for the character cell (col, row).
    pub fn link_at_cell(&self, col: i64, row: i64) -> Option<String> {
        let x = (col as f64 + 0.5) * self.term.char_width() as f64;
        let y = (row as f64 + 0.5) * self.term.char_height() as f64;
        self.link_at(x, y)
    }

    fn spawn(self: &Rc<Self>, profile: &Profile, cwd: Option<&str>) {
        let home = glib::home_dir();
        let shell = resolve_shell(&profile.shell);
        let base: Vec<(String, String)> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        let plan = spawn::plan(&shell, &self.ctx.data_dir, &home, &base);
        // Events arrive only over this pane's own FIFO. Without one (no
        // runtime folder) the shell starts with no integration.
        let weak = Rc::downgrade(self);
        let channel = plan.integration.then(|| {
            Channel::open(move |ev| {
                if let Some(p) = weak.upgrade() {
                    p.on_shell_event(ev);
                }
            })
        });
        let channel = channel.flatten();
        self.integration.set(channel.is_some());
        let mut env: Vec<(String, String)> = base
            .into_iter()
            // A terminal started from a terminal never passes its parent's values on.
            .filter(|(k, _)| k != "PIKKO_TERMINAL_FIFO" && k != "PIKKO_TERMINAL_NONCE")
            .filter(|(k, _)| !plan.env.iter().any(|(pk, _)| pk == k))
            .collect();
        env.extend(plan.env.iter().cloned());
        if let Some(ch) = &channel {
            env.push((
                "PIKKO_TERMINAL_FIFO".into(),
                ch.path().to_string_lossy().into_owned(),
            ));
            env.push(("PIKKO_TERMINAL_NONCE".into(), ch.nonce.clone()));
        }
        *self.channel.borrow_mut() = channel;
        let envv: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let envr: Vec<&str> = envv.iter().map(String::as_str).collect();
        let argv: Vec<&str> = plan.argv.iter().map(String::as_str).collect();

        let start = cwd
            .map(str::to_string)
            .or_else(|| {
                profile
                    .start_dir
                    .as_deref()
                    .map(|d| match d.strip_prefix("~") {
                        Some(rest) => format!("{}{}", home.display(), rest),
                        None => d.to_string(),
                    })
            })
            .filter(|d| Path::new(d).is_dir())
            .unwrap_or_else(|| home.to_string_lossy().into_owned());

        let weak = Rc::downgrade(self);
        self.term.spawn_async(
            vte4::PtyFlags::DEFAULT,
            Some(&start),
            &argv,
            &envr,
            glib::SpawnFlags::DEFAULT,
            || {},
            -1,
            None::<&gio::Cancellable>,
            move |res| match res {
                Ok(pid) => {
                    if let Some(p) = weak.upgrade() {
                        p.pid.set(pid.0);
                    }
                }
                Err(e) => eprintln!("pikko-terminal: could not start the shell: {e}"),
            },
        );
    }

    pub fn pid(&self) -> i32 {
        self.pid.get()
    }

    /// True once the shell has really reported a prompt over the FIFO.
    #[cfg(feature = "test-hooks")]
    pub fn integration_active(&self) -> bool {
        self.marks.active.get()
    }

    /// The folder this pane is in: the OSC 7 URI when the shell sent one,
    /// else what the process itself says.
    pub fn cwd(&self) -> Option<String> {
        // The shell's own report over the FIFO beats a sequence in the output.
        if let Some(dir) = self
            .marks
            .shell_cwd
            .borrow()
            .as_deref()
            .filter(|d| Path::new(d).is_dir())
        {
            return Some(dir.to_string());
        }
        let from_uri = self
            .term
            .current_directory_uri()
            .and_then(|u| dir_from_uri(&u))
            .filter(|p| p.is_dir());
        let dir = from_uri.or_else(|| {
            let pid = self.pid.get();
            (pid > 0)
                .then(|| std::fs::read_link(format!("/proc/{pid}/cwd")).ok())
                .flatten()
        })?;
        Some(dir.to_string_lossy().into_owned())
    }

    /// With `paste`, the only ways this code writes to the pty besides VTE's
    /// own key handling. Each counts in `pty_bytes_fed`.
    pub fn feed_child(&self, bytes: &[u8]) {
        self.ctx
            .pty_bytes_fed
            .set(self.ctx.pty_bytes_fed.get() + bytes.len() as u64);
        self.term.feed_child(bytes);
    }

    pub fn paste(&self, text: &str) {
        self.ctx
            .pty_bytes_fed
            .set(self.ctx.pty_bytes_fed.get() + text.len() as u64);
        self.term.paste_text(text);
    }

    /// Capture-phase key and click controllers: the Enter guard, the paste
    /// guard and broadcast typing.
    fn wire_guard(self: &Rc<Self>) {
        use gdk::{Key, ModifierType as M};
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(p) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let mods = state
                & (M::CONTROL_MASK | M::SHIFT_MASK | M::ALT_MASK | M::SUPER_MASK | M::META_MASK);
            let k = key.to_lower();
            // Ctrl+Shift+V and Shift+Insert paste: read first, then decide.
            if (mods == (M::CONTROL_MASK | M::SHIFT_MASK) && k == Key::v)
                || (mods == M::SHIFT_MASK && k == Key::Insert)
            {
                p.request_paste(false);
                return glib::Propagation::Stop;
            }
            // Right arrow or Tab takes the grey suggestion, when there is one.
            if mods.is_empty()
                && matches!(k, Key::Right | Key::KP_Right | Key::Tab)
                && p.accept_ghost()
            {
                return glib::Propagation::Stop;
            }
            p.note_key();
            // Return, keypad Enter, Ctrl+J and Ctrl+M all end a line.
            let enter = (matches!(k, Key::Return | Key::KP_Enter | Key::ISO_Enter)
                && !mods.intersects(M::ALT_MASK | M::SUPER_MASK | M::META_MASK))
                || (mods == M::CONTROL_MASK && matches!(k, Key::j | Key::m));
            let peers = p.peers_now();
            if enter {
                let swallowed = p.guard_return();
                for q in &peers {
                    // Each pane runs its own guard; one that has none gets the Return.
                    if !q.guard_return() {
                        q.feed_child(b"\r");
                    }
                }
                return if swallowed {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                };
            }
            if !peers.is_empty()
                && let Some(bytes) = crate::broadcast::key_bytes(key, state)
            {
                for q in &peers {
                    q.feed_child(&bytes);
                }
            }
            glib::Propagation::Proceed
        });
        self.term.add_controller(keys);

        // Middle click pastes the primary selection. Left to the program when
        // the shell is known to be running one (it may use the mouse itself).
        let click = gtk4::GestureClick::new();
        click.set_button(gdk::BUTTON_MIDDLE);
        click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |g, _, _, _| {
            let Some(p) = weak.upgrade() else { return };
            if p.marks.active.get() && p.marks.phase.get() == Phase::Running {
                return;
            }
            g.set_state(gtk4::EventSequenceState::Claimed);
            p.request_paste(true);
        });
        self.term.add_controller(click);
    }

    /// True while broadcast has this pane typing into others.
    pub(crate) fn peers_now_pub(&self) -> bool {
        !self.peers_now().is_empty()
    }

    fn peers_now(&self) -> Vec<Rc<Pane>> {
        self.peers
            .borrow()
            .as_ref()
            .map(|f| f())
            .unwrap_or_default()
    }

    /// Reads the clipboard (or the primary selection) as text and pastes it,
    /// or holds it behind the bar when a line of it is dangerous. A paste
    /// with no warning goes straight through, newlines and all.
    pub fn request_paste(self: &Rc<Self>, primary: bool) {
        let display = self.term.display();
        let clipboard = if primary {
            display.primary_clipboard()
        } else {
            display.clipboard()
        };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(Some(text)) = clipboard.read_text_future().await else {
                return;
            };
            if let Some(p) = weak.upgrade() {
                p.paste_checked(text.as_str());
            }
        });
    }

    fn paste_checked(self: &Rc<Self>, text: &str) {
        if text.is_empty() || self.bar.is_shown() {
            return;
        }
        let Some(w) = paste_warning(text) else {
            self.paste(text);
            return;
        };
        let held = text.to_string();
        let (a, b) = (Rc::downgrade(self), Rc::downgrade(self));
        self.bar.show(
            BarKind::Paste,
            &format!("This paste: {}", w.title),
            &w.plain,
            Some(text),
            vec![
                BarAction {
                    label: "Cancel".into(),
                    destructive: false,
                    run: Box::new(move || {
                        if let Some(p) = a.upgrade() {
                            p.bar.hide();
                            p.term.grab_focus();
                        }
                    }),
                },
                BarAction {
                    label: "Paste anyway".into(),
                    destructive: true,
                    run: Box::new(move || {
                        if let Some(p) = b.upgrade() {
                            p.bar.hide();
                            p.paste(&held);
                            p.term.grab_focus();
                        }
                    }),
                },
            ],
        );
    }

    /// The Enter guard. True when the Return was swallowed (the caller must
    /// not let it through). Only between a Prompt and its Command, with
    /// integration on; anything else is left alone.
    pub fn guard_return(self: &Rc<Self>) -> bool {
        let m = &self.marks;
        if !m.active.get() || m.phase.get() != Phase::AtPrompt {
            return false;
        }
        // A second Return while the first is being checked, or while the bar
        // is up, is dropped: the line must not change under the check.
        if self.guard_waiting.get() || self.bar.is_shown() {
            return true;
        }
        self.guard_waiting.set(true);
        let gen_ = self.guard_gen.get().wrapping_add(1);
        self.guard_gen.set(gen_);
        self.feed_child(LINE_REPORT_KEYS);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(GUARD_WAIT, move || {
            if let Some(p) = weak.upgrade()
                && p.guard_waiting.get()
                && p.guard_gen.get() == gen_
            {
                // The shell is busy: the guard is a nudge, not a lock (ruling 11).
                p.guard_waiting.set(false);
                p.ctx.guard_timeouts.set(p.ctx.guard_timeouts.get() + 1);
                p.feed_child(b"\r");
            }
        });
        true
    }

    /// The shell's `line` event arrived while the guard was waiting.
    pub fn guard_line(self: &Rc<Self>, text: &str) {
        if !self.guard_waiting.replace(false) {
            return;
        }
        // The shell sends at most 2900 bytes; cut again on a character edge.
        let mut end = text.len().min(GUARD_MAX_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let line = &text[..end];
        // A `#` line is a question: the Return is still fed, so the shell
        // takes it as a comment and shows a new prompt, and the question goes
        // to agentd. Nothing else is sent, and nothing is run.
        if let Some(q) = parse_ask(line) {
            self.feed_child(b"\r");
            // With broadcast on, every pane gets the Return, but only the
            // pane being typed in asks (the question is sent once).
            if self.peers_now().is_empty() || self.term.has_focus() || self.term.is_focus() {
                self.start_ask(q);
            }
            return;
        }
        // Ask mode: the line is a question, never a command. It is cleared from the prompt
        // (Ctrl+E, Ctrl+U) and sent as a `#` question would be; a line too long to ask stays
        // typed and nothing runs.
        if self.input.mode() == InputMode::Ask && !line.trim().is_empty() {
            match parse_ask(&format!("# {}", line.trim())) {
                Some(q) => {
                    self.feed_child(&[0x05, 0x15]);
                    if self.peers_now().is_empty() || self.term.has_focus() || self.term.is_focus()
                    {
                        self.start_ask(q);
                    }
                }
                None => self.say("That question is too long to ask (500 characters at most)."),
            }
            return;
        }
        match pikko_apps_core::term::danger::classify(line) {
            None => self.feed_child(b"\r"),
            Some(w) => {
                let (a, b) = (Rc::downgrade(self), Rc::downgrade(self));
                let mut actions = vec![
                    BarAction {
                        label: "Cancel".into(),
                        destructive: false,
                        run: Box::new(move || {
                            // The line stays typed; nothing is fed.
                            if let Some(p) = a.upgrade() {
                                p.bar.hide();
                                p.term.grab_focus();
                            }
                        }),
                    },
                    BarAction {
                        label: "Run anyway".into(),
                        destructive: true,
                        run: Box::new(move || {
                            if let Some(p) = b.upgrade() {
                                p.bar.hide();
                                p.feed_child(b"\r");
                                p.term.grab_focus();
                            }
                        }),
                    },
                ];
                if let Some(s) = w.safer {
                    let c = Rc::downgrade(self);
                    let replacement = s.replacement;
                    actions.push(BarAction {
                        label: s.label,
                        destructive: false,
                        run: Box::new(move || {
                            if let Some(p) = c.upgrade() {
                                p.bar.hide();
                                // Ctrl+E, Ctrl+U clear the line; the safer
                                // text is typed, never run.
                                let mut bytes = vec![0x05, 0x15];
                                bytes.extend(
                                    replacement.bytes().filter(|b| *b >= 0x20 && *b != 0x7f),
                                );
                                p.feed_child(&bytes);
                                p.term.grab_focus();
                            }
                        }),
                    });
                }
                self.bar
                    .show(BarKind::Line, &w.title, &w.plain, None, actions);
            }
        }
    }

    /// Sends a `#` question to agentd and shows the card. A newer ask or a
    /// closed card makes an older answer be dropped.
    pub(crate) fn start_ask(self: &Rc<Self>, question: String) {
        let gen_ = self.ask_gen.get().wrapping_add(1);
        self.ask_gen.set(gen_);
        self.card.show_working();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let outcome = gio::spawn_blocking(move || ask::suggest_blocking(question))
                .await
                .unwrap_or_else(|_| Outcome::failed());
            let Some(p) = weak.upgrade() else { return };
            if p.ask_gen.get() != gen_ || !p.card.is_shown() {
                return;
            }
            let put_weak = Rc::downgrade(&p);
            let put: Rc<dyn Fn(&str)> = Rc::new(move |cmd: &str| {
                if let Some(p) = put_weak.upgrade() {
                    p.put_at_prompt(cmd);
                }
            });
            p.card.show_outcome(outcome, put);
        });
    }

    /// Types a checked suggestion at the prompt: Ctrl+E, Ctrl+U clear what is
    /// there, then the command's own text. Never a Return, never a newline.
    pub(crate) fn put_at_prompt(&self, cmd: &str) {
        // The last check before the bytes: one plain line only.
        let Ok(cmd) = validate_suggestion(cmd) else {
            return;
        };
        let mut bytes = vec![0x05, 0x15];
        bytes.extend_from_slice(cmd.as_bytes());
        self.feed_child(&bytes);
        self.term.grab_focus();
    }

    /// The visible rows as text, one string per row.
    pub fn rows(&self) -> Vec<String> {
        let text = self
            .term
            .text_format(vte4::Format::Text)
            .map(|t| t.to_string())
            .unwrap_or_default();
        let mut rows: Vec<String> = text.split('\n').map(|r| r.trim_end().to_string()).collect();
        while rows.last().is_some_and(|r| r.is_empty()) {
            rows.pop();
        }
        rows
    }

    pub fn search_regex(text: &str) -> Option<vte4::Regex> {
        vte4::Regex::for_search(&escape_literal(text), REGEX_FLAGS | PCRE2_CASELESS).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https_open() {
        assert!(link_allowed("https://example.com"));
        assert!(link_allowed("HTTP://example.com/a?b=c"));
        assert!(!link_allowed("file:///etc/passwd"));
        assert!(!link_allowed("javascript:alert(1)"));
        assert!(!link_allowed("ftp://example.com"));
        assert!(!link_allowed("https://"));
        assert!(!link_allowed("https:///x"));
        assert!(!link_allowed("https://exa mple.com"));
        assert!(!link_allowed("https://example.com\n"));
    }

    #[test]
    fn literal_search_escapes_regex_syntax() {
        assert_eq!(escape_literal("a.b*(c)"), "a\\.b\\*\\(c\\)");
        assert_eq!(escape_literal("ok-42"), "ok-42");
    }

    #[test]
    fn osc7_uri_to_folder() {
        assert_eq!(dir_from_uri("file://host/tmp"), Some(PathBuf::from("/tmp")));
        assert_eq!(
            dir_from_uri("file:///home/a%20b"),
            Some(PathBuf::from("/home/a b"))
        );
        assert_eq!(dir_from_uri("http://x/y"), None);
        assert_eq!(dir_from_uri("file://nohost"), None);
    }
}
