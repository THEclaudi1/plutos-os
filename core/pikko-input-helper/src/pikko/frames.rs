//! Window frame rules: compositor client area versus AT-SPI extents.

use pikko_agent::computer::{Point, Rect};

use crate::walk::FRAME_SLACK;

/// Both width and height of AT-SPI's window size are within `FRAME_SLACK` of
/// the compositor's client area. Non-finite sizes never match.
pub fn window_origin_ok(compositor: Rect, atspi_size: (f64, f64)) -> bool {
    let (w, h) = atspi_size;
    w.is_finite()
        && h.is_finite()
        && (w - compositor.width).abs() <= FRAME_SLACK
        && (h - compositor.height).abs() <= FRAME_SLACK
}

/// A window-relative rectangle moved by the window's screen origin.
pub fn to_screen(origin: Point, rel: Rect) -> Rect {
    Rect {
        x: origin.x + rel.x,
        y: origin.y + rel.y,
        width: rel.width,
        height: rel.height,
    }
}

/// `to_screen`, or no frame at all when any number is NaN or infinite.
pub fn screen_frame(origin: Point, rel: Rect) -> Option<Rect> {
    let all = [origin.x, origin.y, rel.x, rel.y, rel.width, rel.height];
    if all.iter().all(|v| v.is_finite()) {
        Some(to_screen(origin, rel))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn size_within_2px_is_ok() {
        assert!(window_origin_ok(
            r(10.0, 10.0, 800.0, 600.0),
            (802.0, 598.0)
        ));
        assert!(window_origin_ok(r(0.0, 0.0, 800.0, 600.0), (800.0, 600.0)));
    }

    #[test]
    fn size_off_by_3px_is_not() {
        assert!(!window_origin_ok(r(0.0, 0.0, 800.0, 600.0), (803.0, 600.0)));
    }

    #[test]
    fn width_ok_height_off_is_not() {
        assert!(!window_origin_ok(r(0.0, 0.0, 800.0, 600.0), (800.0, 603.0)));
    }

    #[test]
    fn non_finite_sizes_are_not_ok() {
        assert!(!window_origin_ok(
            r(0.0, 0.0, 800.0, 600.0),
            (f64::NAN, 600.0)
        ));
        assert!(!window_origin_ok(
            r(0.0, 0.0, 800.0, 600.0),
            (800.0, f64::INFINITY)
        ));
    }

    #[test]
    fn to_screen_adds_origin() {
        let s = to_screen(Point { x: 100.0, y: 50.0 }, r(5.0, 6.0, 20.0, 30.0));
        assert_eq!(s, r(105.0, 56.0, 20.0, 30.0));
    }

    #[test]
    fn non_finite_extents_are_rejected() {
        let o = Point { x: 100.0, y: 50.0 };
        assert!(screen_frame(o, r(f64::NAN, 0.0, 1.0, 1.0)).is_none());
        assert!(screen_frame(o, r(0.0, 0.0, f64::INFINITY, 1.0)).is_none());
        assert!(
            screen_frame(
                Point {
                    x: f64::NAN,
                    y: 0.0
                },
                r(0.0, 0.0, 1.0, 1.0)
            )
            .is_none()
        );
        assert_eq!(
            screen_frame(o, r(1.0, 2.0, 3.0, 4.0)),
            Some(r(101.0, 52.0, 3.0, 4.0))
        );
    }
}
