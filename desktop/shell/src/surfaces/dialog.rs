//! The dialog surface (`pikko://shell/dialog/`): small cards the shell
//! shows by itself, over everything (the overlay layer). Two of them:
//! - the first-plug card (design 9.2.12), centred on a monitor plugged in
//!   for the first time: "Extend, mirror or use only the monitor?". It
//!   never takes the keyboard from the user: the compositor gives it the
//!   keyboard only when it is clicked (or offers it, on demand), and Esc
//!   always closes it, seen by the host before the page. Closed without an
//!   answer, the default it showed (extended to the right) stays.
//! - the unplug toast (`?kind=toast`), at the bottom of the main display,
//!   above the dock: "3 windows moved to the laptop screen", with Dismiss
//!   only. It never takes the keyboard at all, and closes by itself after
//!   [`TOAST_SHOWN`].
//! - the shut-down dialog (`?kind=power`, design 9.5.3), centred on the
//!   main display: the apps still open 10 seconds after they were asked to
//!   close, what holds the computer up, with "Shut down anyway" (armed a
//!   moment after it shows) and Cancel, and "Update and shut down" when an
//!   update is ready. Like the first-plug card it never takes the keyboard
//!   from the user (an app's own save dialog may be open): a click gives it
//!   the keyboard, and Esc, seen by the host first, is Cancel.
//! - the restart toast (`?kind=restart`, design 9.5.2), at the top of the
//!   main display, under the menu bar (the unplug toast and the dock have
//!   the bottom): "Restart to finish updating" with Now and Remind me. It
//!   never takes the keyboard and never closes by itself.

use std::time::Duration;

use gtk4::gdk;
use gtk4_layer_shell::{KeyboardMode, Layer};
use pikko_web_host::layer::{Edges, LayerSpec};

/// The layer-shell namespace of the dialog.
pub const NAMESPACE: &str = "pikko-dialog";

/// The surface's size: the card and its shadow.
pub const SIZE: (i32, i32) = (560, 320);

/// Where the card sits: centred on `monitor`.
pub fn spec(monitor: &gdk::Monitor) -> LayerSpec {
    LayerSpec {
        layer: Layer::Overlay,
        anchors: Edges::NONE,
        exclusive: 0,
        keyboard: KeyboardMode::OnDemand,
        monitor: Some(monitor.clone()),
        namespace: NAMESPACE,
    }
}

/// The toast's page (the dialog surface's query).
pub const TOAST_QUERY: &str = "?kind=toast";
/// The toast surface's size: the toast and its shadow.
pub const TOAST_SIZE: (i32, i32) = (520, 96);
/// How long the toast shows unless dismissed.
pub const TOAST_SHOWN: Duration = Duration::from_secs(10);

/// Where the toast sits: at the bottom of `monitor`, centred, above the
/// dock (which reserves its height). It never has the keyboard.
pub fn toast_spec(monitor: &gdk::Monitor) -> LayerSpec {
    LayerSpec {
        layer: Layer::Overlay,
        anchors: Edges {
            top: false,
            bottom: true,
            left: false,
            right: false,
        },
        exclusive: 0,
        keyboard: KeyboardMode::None,
        monitor: Some(monitor.clone()),
        namespace: NAMESPACE,
    }
}

/// The shut-down dialog's page.
pub const POWER_QUERY: &str = "?kind=power";
/// The shut-down dialog surface's size: the card (a list of apps) and its
/// shadow.
pub const POWER_SIZE: (i32, i32) = (560, 480);

/// The restart toast's page.
pub const RESTART_QUERY: &str = "?kind=restart";
/// The restart toast surface's size.
pub const RESTART_SIZE: (i32, i32) = (560, 96);

/// Where the restart toast sits: at the top of `monitor`, centred, under
/// the menu bar (which reserves its height). It never has the keyboard.
pub fn restart_spec(monitor: &gdk::Monitor) -> LayerSpec {
    LayerSpec {
        layer: Layer::Overlay,
        anchors: Edges {
            top: true,
            bottom: false,
            left: false,
            right: false,
        },
        exclusive: 0,
        keyboard: KeyboardMode::None,
        monitor: Some(monitor.clone()),
        namespace: NAMESPACE,
    }
}
