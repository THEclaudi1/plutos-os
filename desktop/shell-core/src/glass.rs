//! Glass slices: the part of the wallpaper behind the menu bar or the dock,
//! shrunk 8× and blurred once (a box blur, three passes). Pure pixel work on
//! 4-byte pixels, so it tests on any host; the shell feeds it the rendered
//! wallpaper and encodes the result as PNG.

/// How much the slice is shrunk before it is blurred.
pub const SCALE_DOWN: u32 = 8;
/// Box-blur passes (three box blurs come close to a Gaussian).
pub const PASSES: u32 = 3;
/// Blur radius in slice pixels (8 on-screen pixels per slice pixel).
pub const RADIUS: u32 = 2;

/// The slice size for a region of `w`×`h` logical pixels: one eighth, rounded
/// up, at least 1×1 (1440×32 gives 180×4).
pub fn slice_size(w: u32, h: u32) -> (u32, u32) {
    (w.div_ceil(SCALE_DOWN).max(1), h.div_ceil(SCALE_DOWN).max(1))
}

/// A rectangle of the source image, in source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Averages `region` of a `sw`×`sh` image (4 bytes per pixel, `stride` bytes
/// per row) into `dw`×`dh` pixels: every destination pixel is the mean of
/// the source box it covers. The region is clipped to the image.
pub fn downscale(
    src: &[u8],
    sw: u32,
    sh: u32,
    stride: usize,
    region: Region,
    dw: u32,
    dh: u32,
) -> Vec<u8> {
    let x0 = region.x.min(sw);
    let y0 = region.y.min(sh);
    let rw = region.w.min(sw - x0).max(1);
    let rh = region.h.min(sh - y0).max(1);
    let mut out = vec![0u8; dw as usize * dh as usize * 4];
    for dy in 0..dh {
        let sy0 = y0 + (u64::from(dy) * u64::from(rh) / u64::from(dh)) as u32;
        let sy1 = (y0 + (u64::from(dy + 1) * u64::from(rh)).div_ceil(u64::from(dh)) as u32)
            .clamp(sy0 + 1, sh.max(sy0 + 1));
        for dx in 0..dw {
            let sx0 = x0 + (u64::from(dx) * u64::from(rw) / u64::from(dw)) as u32;
            let sx1 = (x0 + (u64::from(dx + 1) * u64::from(rw)).div_ceil(u64::from(dw)) as u32)
                .clamp(sx0 + 1, sw.max(sx0 + 1));
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for sy in sy0..sy1.min(sh) {
                for sx in sx0..sx1.min(sw) {
                    let o = sy as usize * stride + sx as usize * 4;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += u64::from(src[o + c]);
                    }
                    n += 1;
                }
            }
            let o = (dy as usize * dw as usize + dx as usize) * 4;
            for (c, s) in sum.iter().enumerate() {
                out[o + c] = (*s / n.max(1)) as u8;
            }
        }
    }
    out
}

/// Blurs `px` (`w`×`h`, 4 bytes per pixel, tightly packed) in place with
/// `passes` box blurs of `radius`, horizontal then vertical each time. The
/// edges repeat their outermost pixel, so a flat image stays flat.
pub fn box_blur(px: &mut [u8], w: u32, h: u32, radius: u32, passes: u32) {
    let (w, h, r) = (w as usize, h as usize, radius as usize);
    if w == 0 || h == 0 || r == 0 {
        return;
    }
    let mut line = vec![0u8; w.max(h) * 4];
    let mut out = vec![0u8; w.max(h) * 4];
    for _ in 0..passes {
        for y in 0..h {
            for x in 0..w {
                line[x * 4..x * 4 + 4].copy_from_slice(&px[(y * w + x) * 4..(y * w + x) * 4 + 4]);
            }
            blur_line(&line[..w * 4], &mut out[..w * 4], r);
            for x in 0..w {
                px[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&out[x * 4..x * 4 + 4]);
            }
        }
        for x in 0..w {
            for y in 0..h {
                line[y * 4..y * 4 + 4].copy_from_slice(&px[(y * w + x) * 4..(y * w + x) * 4 + 4]);
            }
            blur_line(&line[..h * 4], &mut out[..h * 4], r);
            for y in 0..h {
                px[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&out[y * 4..y * 4 + 4]);
            }
        }
    }
}

/// One running-sum box blur over a line of 4-byte pixels.
fn blur_line(src: &[u8], dst: &mut [u8], r: usize) {
    let n = src.len() / 4;
    let window = (2 * r + 1) as u32;
    for c in 0..4 {
        let at = |i: isize| -> u32 {
            let i = i.clamp(0, n as isize - 1) as usize;
            u32::from(src[i * 4 + c])
        };
        let mut sum: u32 = (-(r as isize)..=r as isize).map(&at).sum();
        for i in 0..n {
            dst[i * 4 + c] = ((sum + window / 2) / window) as u8;
            sum = sum + at(i as isize + r as isize + 1) - at(i as isize - r as isize);
        }
    }
}

/// The whole recipe: `region` of the image, shrunk to [`slice_size`] of the
/// region as it is on screen (`logical_w`×`logical_h`), then blurred.
/// Returns the slice's width, height and pixels.
pub fn glass(
    src: &[u8],
    sw: u32,
    sh: u32,
    stride: usize,
    region: Region,
    logical_w: u32,
    logical_h: u32,
) -> (u32, u32, Vec<u8>) {
    let (dw, dh) = slice_size(logical_w, logical_h);
    let mut px = downscale(src, sw, sh, stride, region, dw, dh);
    box_blur(&mut px, dw, dh, RADIUS, PASSES);
    (dw, dh, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, p: [u8; 4]) -> Vec<u8> {
        (0..w * h).flat_map(|_| p).collect()
    }

    #[test]
    fn slice_is_one_eighth_rounded_up() {
        assert_eq!(slice_size(1440, 32), (180, 4));
        assert_eq!(slice_size(1440, 96), (180, 12));
        assert_eq!(slice_size(1366, 30), (171, 4));
        assert_eq!(slice_size(3, 3), (1, 1));
        assert_eq!(slice_size(0, 0), (1, 1));
    }

    #[test]
    fn downscale_averages_each_box() {
        // 4x2: left half 0, right half 200, shrunk to 2x1 -> [0, 200].
        let mut src = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                let v = if x < 2 { 0 } else { 200 };
                src.extend([v, v, v, 255]);
            }
        }
        let r = Region {
            x: 0,
            y: 0,
            w: 4,
            h: 2,
        };
        let out = downscale(&src, 4, 2, 16, r, 2, 1);
        assert_eq!(out, vec![0, 0, 0, 255, 200, 200, 200, 255]);
        // A mixed box is the mean.
        let out = downscale(&src, 4, 2, 16, r, 1, 1);
        assert_eq!(out, vec![100, 100, 100, 255]);
    }

    #[test]
    fn downscale_reads_only_the_region_and_respects_stride() {
        // 2x2 image with 4 bytes of padding per row; the region is the bottom row.
        let stride = 12;
        let mut src = vec![9u8; stride * 2];
        src[stride..stride + 4].copy_from_slice(&[10, 20, 30, 255]);
        src[stride + 4..stride + 8].copy_from_slice(&[30, 40, 50, 255]);
        let out = downscale(
            &src,
            2,
            2,
            stride,
            Region {
                x: 0,
                y: 1,
                w: 2,
                h: 1,
            },
            1,
            1,
        );
        assert_eq!(out, vec![20, 30, 40, 255]);
    }

    #[test]
    fn blur_keeps_a_flat_image_flat() {
        let mut px = solid(9, 5, [10, 120, 250, 255]);
        let want = px.clone();
        box_blur(&mut px, 9, 5, RADIUS, PASSES);
        assert_eq!(px, want);
    }

    #[test]
    fn blur_spreads_a_spike_and_keeps_it_inside_its_range() {
        let (w, h) = (15u32, 5u32);
        let mut px = solid(w, h, [0, 0, 0, 255]);
        let mid = ((2 * w + 7) * 4) as usize;
        px[mid..mid + 3].copy_from_slice(&[255, 255, 255]);
        box_blur(&mut px, w, h, RADIUS, PASSES);
        let at = |x: u32, y: u32| px[((y * w + x) * 4) as usize];
        assert!(at(7, 2) < 255, "the spike is lowered");
        assert!(at(7, 2) > 0 && at(5, 2) > 0 && at(9, 2) > 0, "and spread");
        assert!(
            at(7, 2) >= at(5, 2) && at(5, 2) >= at(3, 2),
            "falls off with distance"
        );
        assert_eq!(px[3], 255, "alpha stays opaque");
    }

    #[test]
    fn glass_has_the_slice_size_and_the_mean_colour() {
        // A 64x32 image whose top half is one colour.
        let (w, h) = (64u32, 32u32);
        let src = solid(w, h, [40, 80, 160, 255]);
        let (dw, dh, px) = glass(
            &src,
            w,
            h,
            (w * 4) as usize,
            Region { x: 0, y: 0, w, h },
            w,
            h,
        );
        assert_eq!((dw, dh), (8, 4));
        assert_eq!(px.len(), 8 * 4 * 4);
        assert!(px.chunks(4).all(|p| p == [40, 80, 160, 255]));
    }
}
