//! pikko-terminal: Pikko's Terminal window (VTE, tabs, splits, profiles, search).
//!
//! `pikko-terminal [--working-directory <dir>] [--profile <id>]`. Fixed
//! arguments only: there is no `-e` and no command argument (5.3.2). A second
//! launch hands its arguments to the running instance (GApplication
//! `org.pikkoos.Terminal`) and opens another window there.

#![allow(dead_code)] // helpers kept for the tests and the next terminal features
mod app;
mod ask;
mod blocks_ui;
mod broadcast;
mod danger_bar;
mod fix_card;
mod ghost;
mod header_ui;
mod input_bar;
mod integration;
mod marks_ui;
mod pane;
mod paste;
mod profile_ui;
mod saved_ui;
mod scheme;
mod search;
mod suggest_card;
mod tab;
#[cfg(feature = "test-hooks")]
mod test_hooks;
mod window;

use gtk4::prelude::*;

fn main() -> gtk4::glib::ExitCode {
    // Refuse anything but the two fixed options before any toolkit starts.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = app::Args::parse(&args) {
        eprintln!("pikko-terminal: {e}");
        eprintln!("usage: pikko-terminal [--working-directory <dir>] [--profile <id>]");
        std::process::exit(2);
    }
    let application = app::build();
    application.run()
}
