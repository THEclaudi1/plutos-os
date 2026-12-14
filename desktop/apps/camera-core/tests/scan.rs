use image::{Rgb, RgbImage};
use imageproc::geometric_transformations::{Interpolation, Projection, warp_into};
use pikko_camera_core::{Enhance, MAX_PAGES, Point, enhance, find_page, flatten, pages_to_pdf};
use std::process::Command;

const W: u32 = 1200;
const H: u32 = 900;
// Truth corners of the page in the photo: TL, TR, BR, BL.
const TRUTH: [(f32, f32); 4] = [
    (230.0, 120.0),
    (900.0, 170.0),
    (940.0, 780.0),
    (180.0, 720.0),
];

fn page_flat() -> RgbImage {
    // A4-ratio white page with dark text-like bars.
    let (pw, ph) = (700u32, 990u32);
    let mut p = RgbImage::from_pixel(pw, ph, Rgb([245, 245, 240]));
    for row in 0..22u32 {
        let y = 80 + row * 38;
        let len = if row % 5 == 4 { 300 } else { 520 };
        for yy in y..y + 12 {
            for x in 70..70 + len {
                p.put_pixel(x, yy, Rgb([30, 30, 35]));
            }
        }
    }
    p
}

fn skewed_photo() -> RgbImage {
    let page = page_flat();
    let (pw, ph) = (page.width() as f32, page.height() as f32);
    let from = [(0.0, 0.0), (pw, 0.0), (pw, ph), (0.0, ph)];
    let proj = Projection::from_control_points(from, TRUTH).unwrap();
    let mut out = RgbImage::from_pixel(W, H, Rgb([60, 45, 35]));
    warp_into(
        &page,
        &proj,
        Interpolation::Bilinear,
        Rgb([60, 45, 35]),
        &mut out,
    );
    out
}

#[test]
fn finds_the_page_in_a_skewed_photo() {
    let img = skewed_photo();
    let q = find_page(&img).expect("page found");
    let tol = 0.03 * (W as f32).max(H as f32);
    for (got, want) in q.iter().zip(TRUTH.iter()) {
        let d = ((got.x - want.0).powi(2) + (got.y - want.1).powi(2)).sqrt();
        assert!(
            d <= tol,
            "corner {got:?} too far from {want:?} ({d} > {tol})"
        );
    }
}

#[test]
fn no_page_returns_none() {
    let img = RgbImage::from_fn(W, H, |x, y| {
        let v = ((x + y) * 255 / (W + H)) as u8;
        Rgb([v, v, v])
    });
    assert!(find_page(&img).is_none());
}

#[test]
fn flatten_output_is_a_4_to_3_ish_a4_rectangle() {
    let img = skewed_photo();
    let q = find_page(&img).unwrap();
    let flat = flatten(&img, q);
    let ratio = flat.height() as f32 / flat.width() as f32;
    assert!((ratio - 1.414).abs() / 1.414 <= 0.02, "ratio {ratio}");
    assert!(flat.width().max(flat.height()) <= 2480);
    // The page is mostly light after flattening.
    let mid = flat.get_pixel(flat.width() / 2, 5);
    assert!(mid[0] > 180, "top margin should be paper, got {mid:?}");
}

#[test]
fn black_and_white_has_two_levels_only() {
    let img = skewed_photo();
    let q = find_page(&img).unwrap();
    let bw = enhance(&flatten(&img, q), Enhance::BlackWhite);
    let mut levels = std::collections::BTreeSet::new();
    for p in bw.pixels() {
        assert!(p[0] == p[1] && p[1] == p[2]);
        levels.insert(p[0]);
    }
    assert_eq!(levels.len(), 2, "{levels:?}");
    assert!(levels.contains(&0) && levels.contains(&255));
}

fn count(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len()).filter(|w| *w == needle).count()
}

#[test]
fn pdf_has_n_pages_and_a4_size() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("scan.pdf");
    let pages: Vec<RgbImage> = (0..3).map(|_| page_flat()).collect();
    pages_to_pdf(&pages, &out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(count(&bytes, b"/Type /Page\n"), 3);
    assert_eq!(count(&bytes, b"/Type /Pages"), 1);
    assert!(count(&bytes, b"/Count 3") == 1);
    assert_eq!(count(&bytes, b"/MediaBox [0 0 595 842]"), 3);
    assert_eq!(count(&bytes, b"/Filter /DCTDecode"), 3);
    // No leftover temp files next to the output.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn fifty_one_pages_refused() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("big.pdf");
    let tiny = RgbImage::from_pixel(8, 11, Rgb([255, 255, 255]));
    let pages = vec![tiny.clone(); MAX_PAGES + 1];
    assert!(pages_to_pdf(&pages, &out).is_err());
    assert!(!out.exists());
    assert!(pages_to_pdf(&vec![tiny; MAX_PAGES], &out).is_ok());
}

#[test]
fn scan_of_a_blank_frame_says_no_page_found() {
    let blank = RgbImage::from_pixel(W, H, Rgb([128, 128, 128]));
    let err = pikko_camera_core::scan_images(&[blank], Enhance::Colour).unwrap_err();
    assert!(err.to_string().contains("no page found"), "{err}");
}

#[test]
fn cli_writes_nothing_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let inp = dir.path().join("blank.jpg");
    RgbImage::from_pixel(W, H, Rgb([128, 128, 128]))
        .save(&inp)
        .unwrap();
    let out = dir.path().join("out.pdf");
    let res = Command::new(env!("CARGO_BIN_EXE_pikko-scan"))
        .arg(&inp)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(!res.status.success());
    assert!(String::from_utf8_lossy(&res.stderr).contains("no page found"));
    assert!(!out.exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    // Good input succeeds.
    let good = dir.path().join("good.jpg");
    skewed_photo().save(&good).unwrap();
    let res = Command::new(env!("CARGO_BIN_EXE_pikko-scan"))
        .arg(&good)
        .arg("--out")
        .arg(&out)
        .arg("--mode")
        .arg("bw")
        .output()
        .unwrap();
    assert!(
        res.status.success(),
        "{}",
        String::from_utf8_lossy(&res.stderr)
    );
    assert!(out.exists());
    let _ = Point { x: 0.0, y: 0.0 };
}
