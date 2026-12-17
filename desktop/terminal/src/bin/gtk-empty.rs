//! Test-only: an empty GTK 4 window. Its PSS is the memory baseline the
//! Terminal's 30 MB budget is measured against (ruling 1).

use gtk4::prelude::*;

fn main() -> gtk4::glib::ExitCode {
    let app = gtk4::Application::builder()
        .application_id("org.pikkoos.GtkEmpty")
        .build();
    app.connect_activate(|app| {
        let win = gtk4::ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .default_width(960)
            .default_height(600)
            .build();
        win.present();
    });
    app.run()
}
