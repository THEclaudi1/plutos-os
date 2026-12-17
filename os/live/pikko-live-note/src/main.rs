//! The Try-mode note (plan Task 19 Part B, R8): one line at the top centre of every screen
//! of the live session, on a layer-shell surface in the top layer. It never takes the
//! keyboard or the pointer (empty input region), so nothing underneath is blocked. A live-only
//! user unit starts it; it reads nothing, writes nothing and uses no network.

use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow, Label, cairo, gdk};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

/// The exact words (plan R8). The rig test compares this text through AT-SPI.
const NOTE: &str = "Trying Plutos OS. Nothing on this computer is touched.";
/// Fixed layer namespace, so the compositor's rules and the rig can name the surface.
const NAMESPACE: &str = "pikko-live-note";

const CSS: &str = "\
window.pikko-live-note { background: transparent; }\
label.pikko-live-note { background: rgba(20, 24, 32, 0.92); color: #ffffff; \
 padding: 8px 18px; border-radius: 0 0 12px 12px; font-size: 14px; font-weight: 600; }";

fn main() -> gtk4::glib::ExitCode {
    let app = Application::builder().application_id("org.pikkoos.LiveNote").build();
    app.connect_activate(activate);
    app.run()
}

fn activate(app: &Application) {
    if !gtk4_layer_shell::is_supported() {
        // A plain window would sit in the middle of the screen and get in the way.
        eprintln!("pikko-live-note: the compositor has no layer shell; showing nothing");
        app.quit();
        return;
    }
    if let Some(display) = gdk::Display::default() {
        let css = gtk4::CssProvider::new();
        css.load_from_string(CSS);
        gtk4::style_context_add_provider_for_display(&display, &css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    let label = Label::new(Some(NOTE));
    label.add_css_class("pikko-live-note");
    let window = ApplicationWindow::builder()
        .application(app)
        .title(NOTE)
        .decorated(false)
        .resizable(false)
        .child(&label)
        .build();
    window.add_css_class("pikko-live-note");
    window.init_layer_shell();
    window.set_namespace(Some(NAMESPACE));
    window.set_layer(Layer::Top);
    // Anchored to the top edge only, so the compositor centres it across the screen.
    window.set_anchor(Edge::Top, true);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_exclusive_zone(0);
    // Clicks go to whatever is underneath; the note is only to be read.
    window.connect_realize(|w| {
        if let Some(surface) = w.surface() {
            surface.set_input_region(Some(&cairo::Region::create()));
        }
    });
    window.present();
}
