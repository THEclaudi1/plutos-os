mod common;
use common::*;
use pikko_photos_core::exif::{read_exif, resolve_taken};
use pikko_photos_core::{Index, Order, scan};
use std::sync::atomic::AtomicBool;

fn one_photo(e: &Exif, mtime: i64) -> pikko_photos_core::Photo {
    let root = tempfile::tempdir().unwrap();
    let idx = tempfile::tempdir().unwrap();
    write(root.path(), "p.jpg", &with_exif(&jpeg_bytes(30, 20), e));
    set_mtime(&root.path().join("p.jpg"), mtime);
    let index = Index::open(&idx.path().join("i.db")).unwrap();
    scan(root.path(), &index, &AtomicBool::new(false), &|_| {});
    let mut v = index.photos(Order::NewestFirst, 0, 10);
    assert_eq!(v.len(), 1);
    v.remove(0)
}

#[test]
fn null_island_gps_is_ignored() {
    let p = one_photo(
        &Exif {
            gps: Some((0.0, 0.0)),
            ..Default::default()
        },
        1_600_000_000,
    );
    assert_eq!(p.lat_lon, None);
    let p = one_photo(
        &Exif {
            gps: Some((11.0, 76.5)),
            ..Default::default()
        },
        1_600_000_000,
    );
    let (la, lo) = p.lat_lon.expect("gps kept");
    assert!(
        (la - 11.0).abs() < 0.01 && (lo - 76.5).abs() < 0.01,
        "{la} {lo}"
    );
}

#[test]
fn future_clock_uses_mtime() {
    let mtime = 1_600_000_000;
    let p = one_photo(
        &Exif {
            date: Some("2099:01:01 10:00:00"),
            ..Default::default()
        },
        mtime,
    );
    assert_eq!(p.taken_unix, Some(mtime));
    let p = one_photo(
        &Exif {
            date: Some("1980:05:05 10:00:00"),
            ..Default::default()
        },
        mtime,
    );
    assert_eq!(p.taken_unix, Some(mtime));
    let p = one_photo(
        &Exif {
            date: Some("2021:03:04 05:06:07"),
            ..Default::default()
        },
        mtime,
    );
    assert_eq!(p.taken_unix, Some(1_614_834_367));
}

#[test]
fn capture_time_and_orientation_read() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("a.jpg");
    std::fs::write(
        &f,
        with_exif(
            &jpeg_bytes(8, 8),
            &Exif {
                orientation: Some(6),
                date: Some("2021:03:04 05:06:07"),
                ..Default::default()
            },
        ),
    )
    .unwrap();
    let e = read_exif(&f);
    assert_eq!(e.orientation, 6);
    assert!(e.taken_unix.is_some());
    // no exif at all: defaults
    let g = dir.path().join("b.jpg");
    std::fs::write(&g, jpeg_bytes(8, 8)).unwrap();
    let e = read_exif(&g);
    assert_eq!((e.orientation, e.taken_unix, e.lat_lon), (1, None, None));
}

#[test]
fn resolve_taken_bounds() {
    let now = 1_800_000_000; // Jan 2027
    assert_eq!(resolve_taken(Some(1_700_000_000), 5, now), 1_700_000_000);
    assert_eq!(resolve_taken(None, 5, now), 5);
    assert_eq!(resolve_taken(Some(4_000_000_000), 5, now), 5); // 2096
    assert_eq!(resolve_taken(Some(500_000_000), 5, now), 5); // 1985
}
