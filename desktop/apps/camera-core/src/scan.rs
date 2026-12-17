use image::{GrayImage, Luma, Rgb, RgbImage, imageops};
use imageproc::{
    contours::find_contours,
    distance_transform::Norm,
    edges::canny,
    filter::gaussian_blur_f32,
    geometric_transformations::{Interpolation, Projection, warp_into},
    geometry::{approximate_polygon_dp, convex_hull},
    integral_image::{integral_image, sum_image_pixels},
    morphology::dilate,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enhance {
    Colour,
    Greyscale,
    BlackWhite,
}

const WORK_EDGE: f32 = 640.0;
const MIN_COVER: f64 = 0.25;
const MAX_COVER: f64 = 0.985;
const A4_RATIO: f32 = std::f32::consts::SQRT_2;
const MAX_LONG_EDGE: f32 = 2480.0;

fn area(poly: &[imageproc::point::Point<i32>]) -> f64 {
    let n = poly.len();
    let mut s = 0.0f64;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        s += a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64;
    }
    s.abs() / 2.0
}

fn perimeter(poly: &[imageproc::point::Point<i32>]) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            (((a.x - b.x) as f64).powi(2) + ((a.y - b.y) as f64).powi(2)).sqrt()
        })
        .sum()
}

fn order(mut p: [Point; 4]) -> [Point; 4] {
    let by = |f: fn(&Point) -> f32, max: bool, p: &[Point; 4]| {
        let it = p.iter().copied();
        if max {
            it.max_by(|a, b| f(a).total_cmp(&f(b))).unwrap()
        } else {
            it.min_by(|a, b| f(a).total_cmp(&f(b))).unwrap()
        }
    };
    let tl = by(|q| q.x + q.y, false, &p);
    let br = by(|q| q.x + q.y, true, &p);
    let tr = by(|q| q.y - q.x, false, &p);
    let bl = by(|q| q.y - q.x, true, &p);
    p = [tl, tr, br, bl];
    p
}

/// The page outline: largest convex quadrilateral covering at least a quarter of the frame.
pub fn find_page(img: &RgbImage) -> Option<[Point; 4]> {
    let (w, h) = img.dimensions();
    if w < 16 || h < 16 {
        return None;
    }
    let scale = (WORK_EDGE / w.max(h) as f32).min(1.0);
    let (sw, sh) = (
        ((w as f32 * scale) as u32).max(1),
        ((h as f32 * scale) as u32).max(1),
    );
    let small = if scale < 1.0 {
        imageops::resize(img, sw, sh, imageops::FilterType::Triangle)
    } else {
        img.clone()
    };
    let grey: GrayImage = imageops::grayscale(&small);
    let blurred = gaussian_blur_f32(&grey, 1.6);
    let edges = dilate(&canny(&blurred, 25.0, 70.0), Norm::LInf, 1);
    let frame = sw as f64 * sh as f64;

    let mut best: Option<(f64, [Point; 4])> = None;
    for c in find_contours::<i32>(&edges) {
        if c.points.len() < 40 {
            continue;
        }
        let hull = convex_hull(c.points);
        if hull.len() < 4 {
            continue;
        }
        let a = area(&hull);
        if a < MIN_COVER * frame || a > MAX_COVER * frame {
            continue;
        }
        let per = perimeter(&hull);
        let quad = [0.02, 0.03, 0.045, 0.06, 0.08].iter().find_map(|f| {
            let q = approximate_polygon_dp(&hull, per * f, true);
            (q.len() == 4).then_some(q)
        });
        let Some(q) = quad else { continue };
        let qa = area(&q);
        if qa < MIN_COVER * frame || qa > MAX_COVER * frame {
            continue;
        }
        if best.as_ref().is_none_or(|(ba, _)| qa > *ba) {
            let inv = 1.0 / scale;
            let pts = [0, 1, 2, 3].map(|i| Point {
                x: q[i].x as f32 * inv,
                y: q[i].y as f32 * inv,
            });
            best = Some((qa, order(pts)));
        }
    }
    best.map(|(_, q)| q)
}

fn dist(a: Point, b: Point) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// Perspective-warp the quad (TL, TR, BR, BL) to an A4-ratio rectangle, long edge at most 2480 px.
pub fn flatten(img: &RgbImage, quad: [Point; 4]) -> RgbImage {
    let width = (dist(quad[0], quad[1]) + dist(quad[3], quad[2])) / 2.0;
    let height = (dist(quad[0], quad[3]) + dist(quad[1], quad[2])) / 2.0;
    let long = width.max(height).clamp(100.0, MAX_LONG_EDGE);
    let short = (long / A4_RATIO).round();
    let long = long.round();
    // Portrait unless the page is clearly landscape (perspective shortens a portrait page).
    let (ow, oh) = if width > height * 1.2 {
        (long, short)
    } else {
        (short, long)
    };
    let from = quad.map(|p| (p.x, p.y));
    let to = [(0.0, 0.0), (ow, 0.0), (ow, oh), (0.0, oh)];
    let mut out = RgbImage::from_pixel(ow as u32, oh as u32, Rgb([255, 255, 255]));
    if let Some(proj) = Projection::from_control_points(from, to) {
        warp_into(
            img,
            &proj,
            Interpolation::Bilinear,
            Rgb([255, 255, 255]),
            &mut out,
        );
    }
    out
}

pub fn enhance(img: &RgbImage, m: Enhance) -> RgbImage {
    match m {
        Enhance::Colour => img.clone(),
        Enhance::Greyscale => to_rgb(&imageops::grayscale(img)),
        Enhance::BlackWhite => to_rgb(&adaptive_bw(&imageops::grayscale(img))),
    }
}

fn to_rgb(g: &GrayImage) -> RgbImage {
    RgbImage::from_fn(g.width(), g.height(), |x, y| {
        let v = g.get_pixel(x, y)[0];
        Rgb([v, v, v])
    })
}

/// Local-mean threshold with a small bias so paper noise stays white.
fn adaptive_bw(g: &GrayImage) -> GrayImage {
    let (w, h) = g.dimensions();
    let r = (w.max(h) / 40).max(8);
    let integral = integral_image::<_, u32>(g);
    GrayImage::from_fn(w, h, |x, y| {
        let (x0, y0) = (x.saturating_sub(r), y.saturating_sub(r));
        let (x1, y1) = ((x + r).min(w - 1), (y + r).min(h - 1));
        let n = (x1 - x0 + 1) * (y1 - y0 + 1);
        let mean = sum_image_pixels(&integral, x0, y0, x1, y1)[0] / n;
        if g.get_pixel(x, y)[0] as u32 + 14 >= mean {
            Luma([255])
        } else {
            Luma([0])
        }
    })
}
