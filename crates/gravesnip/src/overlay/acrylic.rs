//! Acrylic approximation for the overlay bars: the frozen frame under a
//! bar, blurred, then tinted (the tint is drawn by the caller) with a
//! little noise. Runs on the CPU on a 4x downscaled strip, so a bar costs
//! well under a millisecond and nothing is computed before the overlay is
//! first shown.

use crate::capture::Frame;
use gravesnip_core::geometry::Rect;

pub const DOWNSCALE: u32 = 4;
/// Box blur radius in downscaled pixels; three passes approximate a
/// Gaussian of about 30 px at full size (WinUI acrylic blurs 30 px).
pub const RADIUS: usize = 3;

/// Averages `src` (a `rect` of `frame`, clamped to it) into a frame
/// `DOWNSCALE` times smaller, then box-blurs it three times.
pub fn blurred_strip(frame: &Frame, rect: &Rect) -> Frame {
    let r = rect.intersect(&Rect::xywh(0, 0, frame.width as i32, frame.height as i32));
    let w = (r.width() as u32).div_ceil(DOWNSCALE).max(1);
    let h = (r.height() as u32).div_ceil(DOWNSCALE).max(1);
    let mut acc = vec![[0u32; 4]; (w * h) as usize];
    for y in r.top..r.bottom {
        let sy = ((y - r.top) as u32 / DOWNSCALE) as usize;
        let row = &frame.bgra[y as usize * frame.stride as usize..];
        for x in r.left..r.right {
            let sx = ((x - r.left) as u32 / DOWNSCALE) as usize;
            let a = &mut acc[sy * w as usize + sx];
            let p = &row[x as usize * 4..x as usize * 4 + 3];
            a[0] += p[0] as u32;
            a[1] += p[1] as u32;
            a[2] += p[2] as u32;
            a[3] += 1;
        }
    }
    let mut px: Vec<[f32; 3]> = acc
        .iter()
        .map(|a| {
            if a[3] == 0 {
                [0.0; 3]
            } else {
                [0, 1, 2].map(|c| a[c] as f32 / a[3] as f32)
            }
        })
        .collect();
    for _ in 0..3 {
        px = box_pass(&px, w as usize, h as usize, true);
        px = box_pass(&px, w as usize, h as usize, false);
    }
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for p in px {
        bgra.extend_from_slice(&[
            p[0].round() as u8,
            p[1].round() as u8,
            p[2].round() as u8,
            255,
        ]);
    }
    Frame {
        width: w,
        height: h,
        stride: w * 4,
        bgra,
    }
}

fn box_pass(src: &[[f32; 3]], w: usize, h: usize, horizontal: bool) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; src.len()];
    let (n, m) = if horizontal { (h, w) } else { (w, h) };
    let at = |i: usize, j: usize| if horizontal { i * w + j } else { j * w + i };
    for i in 0..n {
        for j in 0..m {
            let lo = j.saturating_sub(RADIUS);
            let hi = (j + RADIUS).min(m - 1);
            let mut s = [0.0f32; 3];
            for k in lo..=hi {
                let p = src[at(i, k)];
                s[0] += p[0];
                s[1] += p[1];
                s[2] += p[2];
            }
            let c = (hi - lo + 1) as f32;
            out[at(i, j)] = [s[0] / c, s[1] / c, s[2] / c];
        }
    }
    out
}

/// 64x64 grey noise tile (premultiplied BGRA, low alpha), deterministic.
pub fn noise_tile() -> Frame {
    let n = 64u32;
    let mut s: u32 = 0x1234_5678;
    let mut bgra = Vec::with_capacity((n * n * 4) as usize);
    for _ in 0..n * n {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        let v = (s >> 24) as u8;
        // ~2 % opacity noise like WinUI acrylic: premultiply by alpha 5.
        let a = 5u8;
        let pv = (v as u32 * a as u32 / 255) as u8;
        bgra.extend_from_slice(&[pv, pv, pv, a]);
    }
    Frame {
        width: n,
        height: n,
        stride: n * 4,
        bgra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_input_stays_flat() {
        let f = Frame {
            width: 64,
            height: 32,
            stride: 256,
            bgra: [10u8, 20, 30, 255].repeat(64 * 32),
        };
        let b = blurred_strip(&f, &Rect::xywh(4, 4, 40, 20));
        assert_eq!((b.width, b.height), (10, 5));
        assert!(b.bgra.chunks(4).all(|p| p == [10, 20, 30, 255]));
    }

    #[test]
    fn blur_spreads_an_edge() {
        let mut f = Frame {
            width: 64,
            height: 8,
            stride: 256,
            bgra: [0u8, 0, 0, 255].repeat(64 * 8),
        };
        for y in 0..8 {
            for x in 32..64 {
                let o = y * 256 + x * 4;
                f.bgra[o..o + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let b = blurred_strip(&f, &Rect::xywh(0, 0, 64, 8));
        let v = |x: usize| b.bgra[x * 4];
        assert!(v(0) < 10 && v(15) > 245);
        assert!(v(7) > 60 && v(7) < 200, "edge should be soft, got {}", v(7));
    }

    #[test]
    fn noise_is_faint() {
        let n = noise_tile();
        assert!(n.bgra.chunks(4).all(|p| p[3] == 5 && p[0] <= 5));
    }
}
