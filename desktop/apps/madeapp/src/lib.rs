//! The runtime half of "Made for you" apps (spec 7.8), without a toolkit.
//!
//! A made app is a folder kept by `pikko-genapp`'s `Store`. This crate serves
//! its files read-only to the page (`pikko://app/made/<id>/<version>/<file>`),
//! answers the page's four capability calls, and keeps the app's data in its
//! own `data/` folder and nowhere else. The page runs under the host's CSP
//! (`default-src pikko:; connect-src 'none'`), so generated code has no network.
//!
//! `pikko-app-host` wraps [`MadeAppModule`] in its `AppBackend`; that trait
//! lives in the host's own crate, which this one cannot depend on.
#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::type_complexity
)]

mod module;
pub mod runtime;

pub use module::{Done, MAX_NOTIFY_CHARS, MadeAppModule, MadeError, NOTIFY_EVERY};
pub use runtime::{DataError, MAX_KEYS, MAX_VALUE_BYTES, valid_key};
