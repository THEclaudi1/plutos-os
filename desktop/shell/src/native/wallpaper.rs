//! The native wallpaper: one bundled SVG per screen, drawn once per screen
//! size on a background-layer window, and the "glass" slices (the wallpaper
//! behind the menu bar and the dock, blurred once at 1/8 scale) that the web
//! surfaces show as their backdrop.
//!
//! - The SVG is rendered to pixels once, when a screen is attached, when its
//!   size or scale changes, or when its wallpaper choice changes. The SVG
//!   object and its render tree are dropped right after; only the pixels
//!   stay (the picture shows them, the slices are cut from them).
//! - The choice is `wallpaper::resolve` over `org.pikkoos.appearance
//!   wallpaper-mode` (a bundled picture, a kept photo, a slideshow of the
//!   kept photos, or one of the four by time of day), `wallpaper-photo`,
//!   `slideshow-minutes`, `org.pikkoos.shell wallpaper` (the bundled one)
//!   and the clock ([`crate::services::clock::Clock`]). A screen's own
//!   bundled entry in `wallpaper-per-output` still wins. It is worked out
//!   again when a key changes and every minute; the pixels are drawn again
//!   only when the answer or the screen changed, and only the current
//!   picture is kept. A photo that is missing or unreadable shows the
//!   bundled picture instead.
//! - Slices are served on `pikko://shell/glass/<output>/<menubar|dock>.png`
//!   through [`Wallpapers::serve`], and the four SVGs, for the wallpaper
//!   picker's thumbnails, on `pikko://shell/wallpaper/thumbs/<name>.svg`.
//! - The surface takes clicks only where the desktop icons are (on the main
//!   display, [`super::icons`]); everywhere else they go through, as if
//!   there were no surface.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

use gtk4::prelude::*;
use gtk4::{cairo, gdk, gio, glib};
use gtk4_layer_shell::{KeyboardMode, Layer};
use pikko_shell_core::glass::{self, Region};
use pikko_shell_core::wallpaper::{DEFAULT_WALLPAPER, bundled as bundled_name, effective};
use pikko_syscore::prefs::BUNDLED_WALLPAPERS;
use pikko_syscore::wallpaper::{Source, WallpaperMode, resolve};
use pikko_web_host::layer::{Edges, LayerSpec, layer_window, set_input_rects};

use crate::services::clock::{Clock, system_clock, zone_view};
use crate::services::wallpaper_photos;

/// The schema that holds the bundled choice.
const SCHEMA: &str = "org.pikkoos.shell";
/// The schema that holds the mode, the photo and the slideshow's minutes.
const APPEARANCE: &str = "org.pikkoos.appearance";
/// The pictures are drawn on this canvas and scaled to cover the screen.
const CANVAS: (f64, f64) = (1440.0, 900.0);
/// The menu bar reserves 32 px.
pub const MENU_BAR_HEIGHT: u32 = 32;
/// The dock's height until the dock says otherwise (see [`Wallpapers::set_dock_height`]).
pub const DEFAULT_DOCK_HEIGHT: u32 = 96;

/// The four wallpapers shipped with Pikko (`desktop/session/data/wallpapers`).
const BUNDLED: [(&str, &[u8]); 4] = [
    (
        "sunrise",
        include_bytes!("../../../session/data/wallpapers/sunrise.svg"),
    ),
    (
        "dawn",
        include_bytes!("../../../session/data/wallpapers/dawn.svg"),
    ),
    (
        "night",
        include_bytes!("../../../session/data/wallpapers/night.svg"),
    ),
    (
        "monsoon",
        include_bytes!("../../../session/data/wallpapers/monsoon.svg"),
    ),
];

/// Which part of the wallpaper a glass slice is cut from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlassRegion {
    /// The strip behind the 32 px menu bar, along the top.
    MenuBar,
    /// The strip behind the dock, along the bottom, `height` logical pixels tall.
    Dock { height: u32 },
}

/// What a screen is to show.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shown {
    /// One of the four bundled pictures.
    Bundled(&'static str),
    /// A kept photo, by its host-issued name.
    Photo(String),
}

/// What was drawn for a screen.
struct Rendered {
    /// What was asked for (a photo that could not be drawn is shown as the
    /// bundled picture, but the ask stays the photo, so it is not tried
    /// again every minute).
    wanted: Shown,
    /// The screen's size in logical pixels, and its scale.
    logical: (u32, u32),
    scale: u32,
    /// Premultiplied BGRA, `stride` bytes a row, shared with the texture.
    pixels: glib::Bytes,
    stride: usize,
    /// Slices already cut from these pixels.
    slices: HashMap<GlassRegion, glib::Bytes>,
}

struct Inner {
    monitor: gdk::Monitor,
    window: gtk4::Window,
    /// The picture, with the desktop icons over it on the main display.
    overlay: gtk4::Overlay,
    icons: RefCell<Option<gtk4::Widget>>,
    picture: gtk4::Picture,
    settings: Option<gio::Settings>,
    /// `org.pikkoos.appearance`, when the installed schema has the keys.
    appearance: Option<gio::Settings>,
    clock: Rc<dyn Clock>,
    rendered: RefCell<Option<Rendered>>,
    handlers: RefCell<Vec<(glib::Object, glib::SignalHandlerId)>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        for (obj, id) in self.handlers.take() {
            obj.disconnect(id);
        }
    }
}

/// One screen's wallpaper: a background-layer window showing the picture.
#[derive(Clone)]
pub struct WallpaperSurface(Rc<Inner>);

thread_local! {
    static SURFACES: RefCell<Vec<Weak<Inner>>> = const { RefCell::new(Vec::new()) };
    static DOCK_HEIGHT: std::cell::Cell<u32> = const { std::cell::Cell::new(DEFAULT_DOCK_HEIGHT) };
    /// Called after any screen's wallpaper is drawn again (new slices).
    static ON_DRAWN: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
}

/// The wallpapers of every screen.
pub struct Wallpapers;

impl Wallpapers {
    /// Puts the wallpaper on `monitor`: a background-layer window anchored
    /// on every edge, with the picture drawn for the screen's size. It
    /// follows the GSettings choice and the screen's size and scale.
    pub fn attach(app: &gtk4::Application, monitor: &gdk::Monitor) -> WallpaperSurface {
        Self::attach_as(app, monitor, Layer::Background, "pikko-wallpaper")
    }

    /// A first-run cover: the same picture on the overlay layer, hiding
    /// whatever is under it on that screen. It takes every click (nothing
    /// goes through to the desktop) and never the keyboard. It is not a
    /// source of glass slices: the screen's own wallpaper is.
    pub fn attach_cover(
        app: &gtk4::Application,
        monitor: &gdk::Monitor,
        namespace: &'static str,
    ) -> WallpaperSurface {
        Self::attach_as(app, monitor, Layer::Overlay, namespace)
    }

    fn attach_as(
        app: &gtk4::Application,
        monitor: &gdk::Monitor,
        layer: Layer,
        namespace: &'static str,
    ) -> WallpaperSurface {
        let cover = layer == Layer::Overlay;
        let spec = LayerSpec {
            layer,
            anchors: Edges::ALL,
            exclusive: -1,
            keyboard: KeyboardMode::None,
            monitor: Some(monitor.clone()),
            namespace,
        };
        let window = layer_window(app, &spec);
        let picture = gtk4::Picture::new();
        picture.set_content_fit(gtk4::ContentFit::Fill);
        picture.set_can_shrink(true);
        let overlay = gtk4::Overlay::new();
        overlay.set_child(Some(&picture));
        window.set_child(Some(&overlay));
        // Clicks go through (to the compositor's desktop) until icons are
        // put here; a cover takes them all.
        if !cover {
            set_input_rects(&window, &[]);
        }

        let inner = Rc::new(Inner {
            monitor: monitor.clone(),
            window,
            overlay,
            icons: RefCell::new(None),
            picture,
            settings: settings(),
            appearance: appearance_settings(),
            clock: system_clock(),
            rendered: RefCell::new(None),
            handlers: RefCell::new(Vec::new()),
        });
        let surface = WallpaperSurface(inner.clone());

        let on_change = |inner: &Rc<Inner>| {
            let weak = Rc::downgrade(inner);
            move || {
                if let Some(inner) = weak.upgrade() {
                    inner.refresh();
                }
            }
        };
        let mut handlers = Vec::new();
        {
            let f = on_change(&inner);
            let id = monitor.connect_geometry_notify(move |_| f());
            handlers.push((monitor.clone().upcast::<glib::Object>(), id));
            let f = on_change(&inner);
            let id = monitor.connect_scale_notify(move |_| f());
            handlers.push((monitor.clone().upcast::<glib::Object>(), id));
            // The name can arrive after the screen does.
            let f = on_change(&inner);
            let id = monitor.connect_connector_notify(move |_| f());
            handlers.push((monitor.clone().upcast::<glib::Object>(), id));
            if let Some(s) = &inner.settings {
                let f = on_change(&inner);
                let id = s.connect_changed(None, move |_, _| f());
                handlers.push((s.clone().upcast::<glib::Object>(), id));
            }
            if let Some(s) = &inner.appearance {
                let f = on_change(&inner);
                let id = s.connect_changed(None, move |_, _| f());
                handlers.push((s.clone().upcast::<glib::Object>(), id));
            }
        }
        *inner.handlers.borrow_mut() = handlers;

        // Time of day and the slideshow move with the clock: look again
        // every minute. Nothing is drawn unless the answer changed.
        {
            let weak = Rc::downgrade(&inner);
            glib::timeout_add_local(tick_period(), move || match weak.upgrade() {
                Some(inner) => {
                    inner.refresh();
                    glib::ControlFlow::Continue
                }
                None => glib::ControlFlow::Break,
            });
        }

        inner.refresh();
        inner.window.present();
        if !cover {
            SURFACES.with_borrow_mut(|v| {
                v.retain(|w| w.strong_count() > 0);
                v.push(Rc::downgrade(&inner));
            });
        }
        surface
    }

    /// Calls `f` (on the main loop, soon after) whenever a wallpaper has been
    /// drawn again, so surfaces showing its glass can load the new slices.
    pub fn connect_drawn(f: impl Fn() + 'static) {
        ON_DRAWN.with_borrow_mut(|v| v.push(Rc::new(f)));
    }

    /// Tells the glass slices how tall the dock is (logical pixels), as
    /// the host lays the screens out (`watch_outputs`).
    pub fn set_dock_height(height: u32) {
        DOCK_HEIGHT.set(height.clamp(1, 1024));
    }

    /// `pikko://shell/glass/<output>/<menubar|dock>.png` as a [`scheme::Dynamic`]
    /// key (`glass/<output>/<menubar|dock>.png`): the PNG, or `None` for a
    /// screen or a region that does not exist. Also the picker's
    /// thumbnails: `wallpaper/thumbs/<name>.svg` is that bundled SVG.
    ///
    /// [`scheme::Dynamic`]: pikko_web_host::scheme::Dynamic
    pub fn serve(key: &str) -> Option<(glib::Bytes, String)> {
        if let Some(thumb) = key.strip_prefix("wallpaper/thumbs/") {
            let (_, data) = bundled(thumb.strip_suffix(".svg")?)?;
            return Some((glib::Bytes::from_static(data), "image/svg+xml".to_owned()));
        }
        let rest = key.strip_prefix("glass/")?;
        let (output, file) = rest.split_once('/')?;
        let region = match file.strip_suffix(".png")? {
            "menubar" => GlassRegion::MenuBar,
            "dock" => GlassRegion::Dock {
                height: DOCK_HEIGHT.get(),
            },
            _ => return None,
        };
        let surface = SURFACES.with_borrow(|v| {
            v.iter()
                .filter_map(Weak::upgrade)
                .find(|i| i.output() == output)
        })?;
        let png = WallpaperSurface(surface).glass_slice(region)?;
        Some((png, "image/png".to_owned()))
    }
}

/// The settings, or `None` where the schema is not installed (a missing
/// schema would abort the process, so look first).
fn settings() -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(SCHEMA, true)?;
    Some(gio::Settings::new(SCHEMA))
}

/// `org.pikkoos.appearance`, when the installed schema has the three keys
/// this reads (an older one would abort the process on an unknown key).
fn appearance_settings() -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    let schema = source.lookup(APPEARANCE, true)?;
    ["wallpaper-mode", "wallpaper-photo", "slideshow-minutes"]
        .iter()
        .all(|k| schema.has_key(k))
        .then(|| gio::Settings::new(APPEARANCE))
}

/// Picking a bundled picture for every screen in the shell's own picker
/// means "show this one": the mode goes back to `bundled` (a photo, a
/// slideshow or time of day would otherwise hide the pick).
pub fn use_bundled_mode() {
    if let Some(a) = appearance_settings()
        && a.string("wallpaper-mode") != "bundled"
    {
        let _ = a.set_string("wallpaper-mode", "bundled");
    }
}

/// How often the choice is looked at: a minute (under test hooks,
/// `PIKKO_WALLPAPER_TICK_S` seconds, so a rig doesn't wait).
fn tick_period() -> std::time::Duration {
    #[cfg(feature = "test-hooks")]
    if let Some(s) = std::env::var("PIKKO_WALLPAPER_TICK_S")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| (1..=60).contains(s))
    {
        return std::time::Duration::from_secs(s);
    }
    std::time::Duration::from_secs(60)
}

/// The `wallpaper` and `wallpaper-per-output` keys as they are now
/// (sunrise and none without the schema).
pub fn read_choice(settings: Option<&gio::Settings>) -> (String, BTreeMap<String, String>) {
    let Some(s) = settings else {
        return (String::new(), BTreeMap::new());
    };
    let per_output = s
        .value("wallpaper-per-output")
        .get::<HashMap<String, String>>()
        .unwrap_or_default()
        .into_iter()
        .collect();
    (s.string("wallpaper").to_string(), per_output)
}

fn bundled(name: &str) -> Option<(&'static str, &'static [u8])> {
    BUNDLED.iter().find(|(n, _)| *n == name).copied()
}

impl Inner {
    /// The screen's connector name, "" until it is known.
    fn output(&self) -> String {
        self.monitor
            .connector()
            .map(|c| c.to_string())
            .unwrap_or_default()
    }

    /// The wallpaper this screen should show now.
    fn choice(&self) -> Shown {
        let (default, per_output) = read_choice(self.settings.as_ref());
        let output = self.output();
        // A screen's own bundled choice wins in every mode.
        if let Some(own) = per_output
            .get(&output)
            .filter(|n| BUNDLED_WALLPAPERS.contains(&n.as_str()))
            .and_then(|n| bundled_name(n))
        {
            return Shown::Bundled(own);
        }
        let bundled = effective(&default, &BTreeMap::new(), "");
        let Some(a) = &self.appearance else {
            return Shown::Bundled(bundled);
        };
        let mode = match a.string("wallpaper-mode").as_str() {
            "photo" => WallpaperMode::Photo,
            "slideshow" => WallpaperMode::Slideshow,
            "time-of-day" => WallpaperMode::TimeOfDay,
            _ => WallpaperMode::Bundled,
        };
        let photo = a.string("wallpaper-photo");
        let slideshow = if mode == WallpaperMode::Slideshow {
            wallpaper_photos::list()
        } else {
            Vec::new()
        };
        let minutes = u32::try_from(a.int("slideshow-minutes").clamp(5, 1440)).unwrap_or(30);
        let now = self.clock.now();
        let (time, sun) = if mode == WallpaperMode::TimeOfDay {
            zone_view(self.clock.as_ref())
        } else {
            (now.time(), None)
        };
        match resolve(
            mode,
            bundled,
            photo.as_str(),
            &slideshow,
            minutes,
            u64::try_from(now.timestamp()).unwrap_or(0),
            sun,
            time,
        ) {
            Source::Bundled(n) => Shown::Bundled(bundled_name(&n).unwrap_or(DEFAULT_WALLPAPER)),
            Source::Photo(n) => Shown::Photo(n),
        }
    }

    /// Draws again if the choice, the size or the scale changed.
    fn refresh(&self) {
        let geo = self.monitor.geometry();
        let logical = (
            u32::try_from(geo.width()).unwrap_or(0).max(1),
            u32::try_from(geo.height()).unwrap_or(0).max(1),
        );
        let scale = self.monitor.scale().ceil().clamp(1.0, 4.0) as u32;
        let wanted = self.choice();
        if let Some(r) = &*self.rendered.borrow()
            && (&r.wanted, r.logical, r.scale) == (&wanted, logical, scale)
        {
            return;
        }
        let (w, h) = (logical.0 * scale, logical.1 * scale);
        let photo = match &wanted {
            Shown::Photo(name) => wallpaper_photos::render_cover(name, w, h),
            Shown::Bundled(_) => None,
        };
        let drawn = photo.or_else(|| {
            // Bundled, or a photo that is gone or unreadable: the bundled
            // picture (the one the settings name, else the default).
            let name = match &wanted {
                Shown::Bundled(n) => *n,
                Shown::Photo(_) => {
                    let (default, _) = read_choice(self.settings.as_ref());
                    effective(&default, &BTreeMap::new(), "")
                }
            };
            render(name, w, h)
        });
        let Some((pixels, stride)) = drawn else {
            eprintln!("pikko-shell: could not draw the wallpaper");
            return;
        };
        let texture = gdk::MemoryTexture::new(
            i32::try_from(logical.0 * scale).unwrap_or(i32::MAX),
            i32::try_from(logical.1 * scale).unwrap_or(i32::MAX),
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &pixels,
            stride,
        );
        self.picture.set_paintable(Some(&texture));
        *self.rendered.borrow_mut() = Some(Rendered {
            wanted,
            logical,
            scale,
            pixels,
            stride,
            slices: HashMap::new(),
        });
        // Outside this call: listeners may touch other surfaces.
        glib::idle_add_local_once(|| {
            for f in ON_DRAWN.with_borrow(Clone::clone) {
                f();
            }
        });
    }
}

/// Draws wallpaper `name` into `w`×`h` pixels (scaled to cover, anchored at
/// the bottom centre so the hills stay) and returns the pixels and their
/// row stride. The SVG and everything built from it are gone on return.
fn render(name: &str, w: u32, h: u32) -> Option<(glib::Bytes, usize)> {
    let (_, data) = bundled(name)?;
    let svg = gtk4::Svg::from_bytes(&glib::Bytes::from_static(data));
    let (w_f, h_f) = (f64::from(w), f64::from(h));
    let s = (w_f / CANVAS.0).max(h_f / CANVAS.1);
    let snapshot = gtk4::Snapshot::new();
    snapshot.translate(&gtk4::graphene::Point::new(
        ((w_f - CANVAS.0 * s) / 2.0) as f32,
        (h_f - CANVAS.1 * s) as f32,
    ));
    snapshot.scale(s as f32, s as f32);
    svg.snapshot(&snapshot, CANVAS.0, CANVAS.1);
    let node = snapshot.to_node()?;

    let surface = cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        i32::try_from(w).ok()?,
        i32::try_from(h).ok()?,
    )
    .ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        node.draw(&cr);
    }
    // The render tree held the SVG; free both before keeping the pixels.
    drop(node);
    drop(svg);
    surface.flush();
    let stride = usize::try_from(surface.stride()).ok()?;
    let data = surface.take_data().ok()?;
    Some((glib::Bytes::from_owned(data), stride))
}

impl WallpaperSurface {
    /// The screen's connector name (`HDMI-A-1`).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn output(&self) -> String {
        self.0.output()
    }

    pub fn monitor(&self) -> &gdk::Monitor {
        &self.0.monitor
    }

    pub fn window(&self) -> &gtk4::Window {
        &self.0.window
    }

    /// Puts `icons` over the picture (`None`: takes them away). The caller
    /// sets where the surface takes clicks.
    pub fn set_icons(&self, icons: Option<&gtk4::Widget>) {
        if let Some(old) = self.0.icons.take() {
            self.0.overlay.remove_overlay(&old);
        }
        if let Some(w) = icons {
            self.0.overlay.add_overlay(w);
            *self.0.icons.borrow_mut() = Some(w.clone());
        }
    }

    /// Whether this is the same screen's surface as `other`.
    pub fn same(&self, other: &WallpaperSurface) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Removes the surface (the screen went away).
    pub fn close(&self) {
        self.0.window.close();
    }

    /// The wallpaper behind `region`, shrunk to 1/8 and blurred once (box
    /// blur, three passes), as a PNG. Cut on first use, then kept until the
    /// wallpaper is drawn again.
    pub fn glass_slice(&self, region: GlassRegion) -> Option<glib::Bytes> {
        let mut guard = self.0.rendered.borrow_mut();
        let r = guard.as_mut()?;
        if let Some(png) = r.slices.get(&region) {
            return Some(png.clone());
        }
        let (lw, lh) = r.logical;
        let strip = match region {
            GlassRegion::MenuBar => MENU_BAR_HEIGHT,
            GlassRegion::Dock { height } => height,
        }
        .clamp(1, lh);
        let top = match region {
            GlassRegion::MenuBar => 0,
            GlassRegion::Dock { .. } => lh - strip,
        };
        let src = Region {
            x: 0,
            y: top * r.scale,
            w: lw * r.scale,
            h: strip * r.scale,
        };
        let (dw, dh, px) = glass::glass(
            &r.pixels,
            lw * r.scale,
            lh * r.scale,
            r.stride,
            src,
            lw,
            strip,
        );
        let texture = gdk::MemoryTexture::new(
            i32::try_from(dw).ok()?,
            i32::try_from(dh).ok()?,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &glib::Bytes::from_owned(px),
            usize::try_from(dw).ok()? * 4,
        );
        let png = texture.save_to_png_bytes();
        r.slices.insert(region, png.clone());
        Some(png)
    }
}
