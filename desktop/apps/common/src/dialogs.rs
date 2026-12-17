//! Native open and save choosers. They return a **token**, never a path.
//!
//! The chooser itself is a trait so the rest can be used without a screen;
//! [`GtkChooser`] (feature `gtk`) is the real one, a `gtk::FileDialog`
//! parented to the app's window (`AppCtx.window.parent()`). A chosen path
//! must lie under the window's roots, or nothing is returned.

use std::path::PathBuf;

use async_trait::async_trait;

use crate::tokens::{PathCtx, issue_existing, issue_save_target, with_extension};

#[async_trait(?Send)]
pub trait Chooser {
    /// Ask for one file with one of `extensions` (no dot); `None` if cancelled.
    async fn open(&self, title: &str, extensions: &[&str]) -> Option<PathBuf>;
    /// Ask where to save, starting from `suggested_name` (already ending in
    /// `extension`); `None` if cancelled.
    async fn save(&self, title: &str, suggested_name: &str, extension: &str) -> Option<PathBuf>;
}

/// The open dialog. `Ok(None)` when cancelled; `Ok(Some(token))` otherwise.
pub async fn open_token(
    chooser: &dyn Chooser,
    ctx: &impl PathCtx,
    title: &str,
    extensions: &[&str],
) -> Result<Option<String>, String> {
    match chooser.open(title, extensions).await {
        None => Ok(None),
        Some(path) => issue_existing(ctx, &path).map(Some),
    }
}

/// The save dialog. The suggested name is cut to a plain file name and given
/// the fixed `extension`; the result is a token for the chosen place, which
/// is checked again whenever it is written to.
pub async fn save_token(
    chooser: &dyn Chooser,
    ctx: &impl PathCtx,
    title: &str,
    suggested: &str,
    extension: &str,
) -> Result<Option<String>, String> {
    let plain = suggested
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches('.');
    let plain = if plain.is_empty() { "Untitled" } else { plain };
    let name = with_extension(plain, extension);
    match chooser.save(title, &name, extension).await {
        None => Ok(None),
        Some(path) => issue_save_target(ctx, &path, extension).map(Some),
    }
}

#[cfg(feature = "gtk")]
pub use gtk_chooser::GtkChooser;

#[cfg(feature = "gtk")]
mod gtk_chooser {
    use super::*;
    use gtk4::gio;
    use gtk4::prelude::*;

    /// A `gtk::FileDialog` above the app's window.
    pub struct GtkChooser {
        pub parent: Option<gtk4::Window>,
    }

    fn filters(title: &str, extensions: &[&str]) -> Option<(gio::ListStore, gtk4::FileFilter)> {
        if extensions.is_empty() {
            return None;
        }
        let filter = gtk4::FileFilter::new();
        filter.set_name(Some(title));
        for e in extensions {
            filter.add_suffix(e);
        }
        let store = gio::ListStore::new::<gtk4::FileFilter>();
        store.append(&filter);
        Some((store, filter))
    }

    #[async_trait(?Send)]
    impl Chooser for GtkChooser {
        async fn open(&self, title: &str, extensions: &[&str]) -> Option<PathBuf> {
            let dialog = gtk4::FileDialog::builder().title(title).modal(true).build();
            if let Some((store, default)) = filters(title, extensions) {
                dialog.set_filters(Some(&store));
                dialog.set_default_filter(Some(&default));
            }
            let file = dialog.open_future(self.parent.as_ref()).await.ok()?;
            file.path()
        }

        async fn save(
            &self,
            title: &str,
            suggested_name: &str,
            extension: &str,
        ) -> Option<PathBuf> {
            let dialog = gtk4::FileDialog::builder()
                .title(title)
                .modal(true)
                .initial_name(suggested_name)
                .build();
            if let Some((store, default)) = filters(title, &[extension]) {
                dialog.set_filters(Some(&store));
                dialog.set_default_filter(Some(&default));
            }
            let file = dialog.save_future(self.parent.as_ref()).await.ok()?;
            file.path()
        }
    }
}
