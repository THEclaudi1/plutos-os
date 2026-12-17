//! pikko-camera: the Camera window. No arguments; a second launch brings the
//! running window forward (GApplication id `org.pikkoos.Camera`).
#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::type_complexity
)]

use gtk4::prelude::*;

fn main() -> gtk4::glib::ExitCode {
    // SAFETY: first thing in main, before GTK, WebKit or any other thread.
    unsafe { pikko_web_host::view::scrub_inspector_env() };
    pikko_camera::build().run()
}
