//! The on-screen display (design 9.2.7): a small web surface above the
//! dock on the main screen (the first one listed), over everything (the
//! overlay layer), shown when a volume or brightness key changes the level
//! through the shell and closed [`OSD_SHOWN`] after the last change (timed
//! from when its page is ready). It takes no keyboard and no clicks.
//!
//! [`OSD_SHOWN`]: pikko_shell_core::osd::OSD_SHOWN

use std::time::Duration;

use gtk4::gdk;
use gtk4_layer_shell::{KeyboardMode, Layer};
use pikko_web_host::layer::{Edges, LayerSpec};

/// The layer-shell namespace of the OSD.
pub const NAMESPACE: &str = "pikko-osd";

/// The surface's size: the OSD's pill and its shadow.
pub const SIZE: (i32, i32) = (320, 96);

/// How long the OSD may wait for its page before it is closed anyway.
pub const LOAD_GRACE: Duration = Duration::from_secs(10);

/// Where the OSD sits on `monitor`: centred at the bottom, above the dock
/// (which reserves its height).
pub fn spec(monitor: &gdk::Monitor) -> LayerSpec {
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
