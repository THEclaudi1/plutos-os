//! Pikko Photos core: scan `~/Pictures`, read EXIF, keep a SQLite index and make thumbnails.
//! GTK-free. Never writes to the photo folder.
#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::type_complexity
)]

pub mod edits;
pub mod exif;
mod index;
mod places;
mod scan;
mod thumb;

pub use index::{Index, NewPhoto, Order, Photo};
pub use places::{
    Group, GroupBy, GroupKind, Place, PlaceIndex, groups, month_group, place_key, place_title,
};
pub use scan::{ScanProgress, ScanReport, scan, scan_with_threads};
pub use thumb::thumbnail;

/// Nothing bigger than this many pixels is ever decoded.
pub const MAX_PIXELS: u64 = 100_000_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("image: {0}")]
    Image(#[from] image::ImageError),
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("image too large: {0} x {1}")]
    TooLarge(u32, u32),
    #[error("unsupported or empty file")]
    Unsupported,
}

pub type Result<T> = std::result::Result<T, Error>;
