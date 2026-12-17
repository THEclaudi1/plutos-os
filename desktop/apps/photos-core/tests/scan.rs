mod common;
use common::*;
use pikko_photos_core::{Index, Order, scan, thumbnail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

fn tree_state(root: &Path) -> BTreeMap<String, (String, std::time::SystemTime)> {
    let mut m = BTreeMap::new();
    for e in walkdir::WalkDir::new(root).follow_links(false) {
        let e = e.unwrap();
        let md = std::fs::symlink_metadata(e.path()).unwrap();
        let hash = if md.is_file() {
            format!("{:x}", Sha256::digest(std::fs::read(e.path()).unwrap()))
        } else {
            String::new()
        };
        m.insert(
            e.path().strip_prefix(root).unwrap().display().to_string(),
            (hash, md.modified().unwrap()),
        );
    }
    m
}

fn no_progress(_: pikko_photos_core::ScanProgress) {}

#[test]
fn scan_survives_corrupt_and_odd_files() {
    let root = tempfile::tempdir().unwrap();
    let idx_dir = tempfile::tempdir().unwrap();
    let r = root.path();
    let good_jpeg = jpeg_bytes(64, 48);
    let good_png = png_bytes(40, 30);
    let mut valid = 0u64;
    for i in 0..900 {
        write(r, &format!("a/{i}.jpg"), &jpeg_bytes(16 + (i % 5), 12));
        valid += 1;
    }
    for i in 0..900 {
        write(r, &format!("b/{i}.PNG"), &png_bytes(10 + (i % 7), 8));
        valid += 1;
    }
    // duplicate names in two folders
    write(r, "x/same.jpg", &good_jpeg);
    write(r, "y/same.jpg", &good_jpeg);
    valid += 2;
    // odd but valid: garbage EXIF tag, GPS 0,0, year 2099
    write(
        r,
        "odd/garbage.jpg",
        &with_exif(
            &good_jpeg,
            &Exif {
                garbage: true,
                orientation: Some(1),
                ..Default::default()
            },
        ),
    );
    write(
        r,
        "odd/null.jpg",
        &with_exif(
            &good_jpeg,
            &Exif {
                gps: Some((0.0, 0.0)),
                ..Default::default()
            },
        ),
    );
    write(
        r,
        "odd/future.jpg",
        &with_exif(
            &good_jpeg,
            &Exif {
                date: Some("2099:01:01 10:00:00"),
                ..Default::default()
            },
        ),
    );
    valid += 3;
    // bad ones
    write(r, "bad/zero.jpg", b"");
    write(r, "bad/half.jpg", &good_jpeg[..good_jpeg.len() / 2]);
    write(r, "bad/half.png", &good_png[..good_png.len() / 2]);
    write(r, "bad/text.jpg", b"this is not an image at all");
    let bad = 4u64;
    // not photos at all
    write(r, "notes.txt", b"hello");
    // a symlink loop and a symlink to a file
    std::os::unix::fs::symlink(r, r.join("a/loop")).unwrap();
    std::os::unix::fs::symlink(r.join("x/same.jpg"), r.join("link.jpg")).unwrap();

    let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
    let cancel = AtomicBool::new(false);
    let rep = scan(r, &index, &cancel, &no_progress);
    assert_eq!(index.count(), valid, "{rep:?}");
    assert_eq!(rep.skipped, bad, "{rep:?}");
    assert_eq!(rep.examined, valid + bad);
    assert!(!rep.cancelled);
}

#[test]
fn scan_never_modifies_originals() {
    let root = tempfile::tempdir().unwrap();
    let idx_dir = tempfile::tempdir().unwrap();
    for i in 0..20 {
        write(
            root.path(),
            &format!("d{}/{i}.jpg", i % 3),
            &jpeg_bytes(20, 20),
        );
    }
    write(root.path(), "z/bad.jpg", b"junk");
    set_mtime(&root.path().join("d0/0.jpg"), 1_500_000_000);
    let before = tree_state(root.path());
    let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
    scan(root.path(), &index, &AtomicBool::new(false), &no_progress);
    scan(root.path(), &index, &AtomicBool::new(false), &no_progress);
    assert_eq!(before, tree_state(root.path()));
}

#[test]
fn rescan_is_incremental() {
    let root = tempfile::tempdir().unwrap();
    let idx_dir = tempfile::tempdir().unwrap();
    for i in 0..10 {
        write(root.path(), &format!("{i}.jpg"), &jpeg_bytes(20, 20));
    }
    let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
    let c = AtomicBool::new(false);
    assert_eq!(scan(root.path(), &index, &c, &no_progress).examined, 10);
    assert_eq!(scan(root.path(), &index, &c, &no_progress).examined, 0);
    set_mtime(&root.path().join("3.jpg"), 1_400_000_000);
    let rep = scan(root.path(), &index, &c, &no_progress);
    assert_eq!(rep.examined, 1);
    assert_eq!(index.count(), 10);
}

#[test]
fn forget_missing_drops_deleted_files() {
    let root = tempfile::tempdir().unwrap();
    let idx_dir = tempfile::tempdir().unwrap();
    for i in 0..4 {
        write(root.path(), &format!("{i}.jpg"), &jpeg_bytes(20, 20));
    }
    let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
    scan(root.path(), &index, &AtomicBool::new(false), &no_progress);
    std::fs::remove_file(root.path().join("2.jpg")).unwrap();
    index.forget_missing(root.path());
    assert_eq!(index.count(), 3);
    assert!(
        index
            .photos(Order::NewestFirst, 0, 10)
            .iter()
            .all(|p| p.rel_path != "2.jpg")
    );
}

#[test]
fn cancel_stops_within_one_file() {
    let root = tempfile::tempdir().unwrap();
    let idx_dir = tempfile::tempdir().unwrap();
    for i in 0..50 {
        write(root.path(), &format!("{i}.jpg"), &jpeg_bytes(20, 20));
    }
    let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
    let cancel = AtomicBool::new(false);
    let rep = pikko_photos_core::scan_with_threads(
        root.path(),
        &index,
        &cancel,
        &|_| cancel.store(true, Ordering::SeqCst),
        1,
    );
    assert!(rep.cancelled);
    assert_eq!(rep.examined, 1, "{rep:?}");
    // with the default four threads, at most one file per thread is in flight, plus the one whose result raised the flag
    let idx2 = Index::open(&idx_dir.path().join("index2.db")).unwrap();
    let cancel2 = AtomicBool::new(false);
    let rep = scan(root.path(), &idx2, &cancel2, &|_| {
        cancel2.store(true, Ordering::SeqCst)
    });
    assert!(rep.cancelled && rep.examined <= 5, "{rep:?}");
}

#[test]
fn thumbnail_respects_orientation() {
    let dir = tempfile::tempdir().unwrap();
    // landscape pixels, orientation 6 (rotate 90 CW) means the photo is portrait
    let src = dir.path().join("o6.jpg");
    std::fs::write(
        &src,
        with_exif(
            &jpeg_bytes(600, 400),
            &Exif {
                orientation: Some(6),
                ..Default::default()
            },
        ),
    )
    .unwrap();
    let out = dir.path().join("t/o6.thumb.jpg");
    thumbnail(&src, 256, &out).unwrap();
    let t = image::open(&out).unwrap();
    assert_eq!(t.height(), 256);
    assert!((170..=171).contains(&t.width()), "{}", t.width());
    // no stray temp files next to the output
    assert_eq!(std::fs::read_dir(out.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn huge_dimension_file_is_skipped_not_decoded() {
    let root = tempfile::tempdir().unwrap();
    let idx_dir = tempfile::tempdir().unwrap();
    write(root.path(), "huge.png", &png_header_only(60_000, 60_000));
    write(root.path(), "ok.png", &png_bytes(10, 10));
    let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
    let rep = scan(root.path(), &index, &AtomicBool::new(false), &no_progress);
    assert_eq!(rep.skipped, 1, "{rep:?}");
    assert_eq!(index.count(), 1);
    let out = root.path().join("../huge-thumb.jpg");
    assert!(thumbnail(&root.path().join("huge.png"), 256, &out).is_err());
}

#[test]
fn jpeg_with_data_after_eoi_is_kept() {
    // motion photos append an MP4, MPF files append further images: all valid JPEGs
    let root = tempfile::tempdir().unwrap();
    let idx_dir = tempfile::tempdir().unwrap();
    let good = jpeg_bytes(64, 48);
    let mut motion = good.clone();
    motion.extend_from_slice(b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom");
    motion.extend(std::iter::repeat_n(0xA5u8, 4096));
    write(root.path(), "motion.jpg", &motion);
    let mut mpf = with_exif(&good, &Exif::default());
    mpf.extend_from_slice(&jpeg_bytes(16, 12)); // a second, complete image
    write(root.path(), "mpf.jpeg", &mpf);
    write(root.path(), "ok.jpg", &good);
    write(root.path(), "cut.jpg", &good[..good.len() - 40]); // still cut off
    let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
    let rep = scan(root.path(), &index, &AtomicBool::new(false), &no_progress);
    assert_eq!(index.count(), 3, "{rep:?}");
    assert_eq!(rep.skipped, 1, "{rep:?}");
}

#[cfg(feature = "heic")]
mod heic {
    use super::*;

    const ORIENT6: &[u8] = include_bytes!("fixtures/orient6.heic"); // 96x64 pixels, irot + EXIF 6
    const HUGE: &[u8] = include_bytes!("fixtures/huge.heic"); // 11000x10000, over the cap

    #[test]
    fn heic_is_indexed_and_thumbnail_is_turned_once() {
        let root = tempfile::tempdir().unwrap();
        let idx_dir = tempfile::tempdir().unwrap();
        write(root.path(), "IMG_1.HEIC", ORIENT6);
        let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
        let rep = scan(root.path(), &index, &AtomicBool::new(false), &no_progress);
        assert_eq!((index.count(), rep.skipped), (1, 0), "{rep:?}");
        let p = &index.photos(Order::NewestFirst, 0, 10)[0];
        // libheif already turned it: portrait, and no second turn left for the viewer
        assert_eq!((p.width, p.height, p.orientation), (64, 96, 1));
        let out = root.path().join("../heic-thumb.jpg");
        thumbnail(&root.path().join("IMG_1.HEIC"), 256, &out).unwrap();
        let t = image::open(&out).unwrap();
        assert_eq!((t.width(), t.height()), (64, 96));
    }

    #[test]
    fn heic_over_the_pixel_cap_is_skipped_and_not_decoded() {
        let root = tempfile::tempdir().unwrap();
        let idx_dir = tempfile::tempdir().unwrap();
        write(root.path(), "huge.heic", HUGE);
        write(root.path(), "ok.heic", ORIENT6);
        let index = Index::open(&idx_dir.path().join("index.db")).unwrap();
        let rep = scan(root.path(), &index, &AtomicBool::new(false), &no_progress);
        assert_eq!((index.count(), rep.skipped), (1, 1), "{rep:?}");
        let out = root.path().join("../huge-heic-thumb.jpg");
        assert!(thumbnail(&root.path().join("huge.heic"), 256, &out).is_err());
    }
}
