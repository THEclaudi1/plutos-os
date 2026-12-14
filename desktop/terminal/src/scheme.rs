//! Colour schemes. `FollowSystem` reads the desktop's `color-scheme`, and a
//! high-contrast scheme is used whenever `org.gnome.desktop.a11y.interface
//! high-contrast` is set (or the profile asks for it).

use gtk4::gdk::RGBA;
use gtk4::gio;
use gtk4::prelude::*;
use pikko_apps_core::term::profiles::Scheme;

pub struct Palette {
    pub fg: RGBA,
    pub bg: RGBA,
    pub colors: Vec<RGBA>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Light,
    Dark,
    HighContrast,
}

fn rgba(s: &str) -> RGBA {
    RGBA::parse(s).unwrap_or(RGBA::BLACK)
}

fn palette(look: Look) -> Palette {
    let (fg, bg, list): (&str, &str, [&str; 16]) = match look {
        Look::Dark => (
            "#F4E6D2",
            "#16141A",
            [
                "#27242A", "#C98E62", "#7FD1A0", "#F4E6D2", "#8CCBEA", "#C9A7FF", "#7FDCE0",
                "#DBD4CA", "#5A5362", "#D7B193", "#A0E6BC", "#F5ECE0", "#BEE1F1", "#DCC6FF",
                "#A3EEF1", "#FFFFFF",
            ],
        ),
        Look::Light => (
            "#16141A",
            "#FAF9F8",
            [
                "#16141A", "#C2410C", "#15803D", "#A16207", "#1D4ED8", "#7E22CE", "#0E7490",
                "#58515f", "#776E81", "#EA580C", "#16A34A", "#CA8A04", "#2563EB", "#9333EA",
                "#0891B2", "#2C2930",
            ],
        ),
        Look::HighContrast => (
            "#FFFFFF",
            "#000000",
            [
                "#000000", "#FF6B6B", "#5CFF8A", "#FFFF55", "#87C8E6", "#FF8CFF", "#55FFFF",
                "#E0E0E0", "#808080", "#FF9A9A", "#9AFFB6", "#FFFF99", "#ABD8ED", "#FFB3FF",
                "#99FFFF", "#FFFFFF",
            ],
        ),
    };
    Palette {
        fg: rgba(fg),
        bg: rgba(bg),
        colors: list.iter().map(|c| rgba(c)).collect(),
    }
}

/// A GSettings schema that may be missing: looked up first, so that a
/// missing schema never aborts the process.
fn settings(schema: &str) -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    source.lookup(schema, true)?;
    Some(gio::Settings::new(schema))
}

pub struct System {
    interface: Option<gio::Settings>,
    a11y: Option<gio::Settings>,
}

impl System {
    pub fn new() -> System {
        System {
            interface: settings("org.gnome.desktop.interface"),
            a11y: settings("org.gnome.desktop.a11y.interface"),
        }
    }

    /// Runs `f` whenever the colour scheme or high-contrast setting changes.
    pub fn watch(&self, f: impl Fn() + Clone + 'static) {
        if let Some(s) = &self.interface {
            let f = f.clone();
            s.connect_changed(Some("color-scheme"), move |_, _| f());
        }
        if let Some(s) = &self.a11y {
            s.connect_changed(Some("high-contrast"), move |_, _| f());
        }
    }

    fn high_contrast(&self) -> bool {
        self.a11y
            .as_ref()
            .is_some_and(|s| s.boolean("high-contrast"))
    }

    fn dark(&self) -> bool {
        self.interface
            .as_ref()
            .is_some_and(|s| s.string("color-scheme") == "prefer-dark")
    }

    pub fn look(&self, scheme: Scheme) -> Look {
        match scheme {
            Scheme::Light => Look::Light,
            Scheme::Dark => Look::Dark,
            Scheme::HighContrast => Look::HighContrast,
            Scheme::FollowSystem => {
                if self.high_contrast() {
                    Look::HighContrast
                } else if self.dark() {
                    Look::Dark
                } else {
                    Look::Light
                }
            }
        }
    }

    pub fn palette(&self, scheme: Scheme) -> Palette {
        palette(self.look(scheme))
    }
}
