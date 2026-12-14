//! Notification banners (design 9.2.7): one web surface at the top right
//! of the main screen (the first one listed), over everything (the overlay
//! layer), that exists only while a banner shows. At most three banners,
//! oldest first (the store decides; the host sends the `banners` event on
//! every change). It takes no keyboard, and takes clicks only on the cards
//! (the page sets its input rects and asks for the height they need).
//! Notification text is outside text: plain text, text nodes only, and
//! never sent to agentd.

use gtk4::gdk;
use gtk4_layer_shell::{KeyboardMode, Layer};
use pikko_web_host::layer::{Edges, LayerSpec};

/// The layer-shell namespace of the banners.
pub const NAMESPACE: &str = "pikko-banners";

/// The surface's width: a 360 px card and its margins.
pub const WIDTH: i32 = 392;
/// Its height until the page asks for what its cards need.
pub const START_HEIGHT: i32 = 140;

/// Where the banners sit on `monitor`: its top right corner, below the
/// menu bar (which reserves its height).
pub fn spec(monitor: &gdk::Monitor) -> LayerSpec {
    LayerSpec {
        layer: Layer::Overlay,
        anchors: Edges {
            top: true,
            bottom: false,
            left: false,
            right: true,
        },
        exclusive: 0,
        keyboard: KeyboardMode::None,
        monitor: Some(monitor.clone()),
        namespace: NAMESPACE,
    }
}
