//! The screenshot editor's model, without any drawing: the document
//! (image plus annotations), undo history, ink smoothing, shape geometry,
//! hit testing, crop and zoom maths, quick redaction and QR payloads.
//!
//! Every coordinate here is in image pixels of the original (uncropped)
//! image unless a function says otherwise.

pub mod doc;
pub mod history;
pub mod ink;
pub mod qr;
pub mod redact;
pub mod ruler;
pub mod shape;
pub mod tool;
pub mod view;

/// A point in floating point pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    pub const fn new(x: f32, y: f32) -> Pt {
        Pt { x, y }
    }
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
    pub fn scale(self, s: f32) -> Pt {
        Pt::new(self.x * s, self.y * s)
    }
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    pub fn dist(self, o: Pt) -> f32 {
        self.sub(o).len()
    }
    /// Rotates around `c` by `deg` degrees (clockwise on screen, y down).
    pub fn rotate_around(self, c: Pt, deg: f32) -> Pt {
        if deg == 0.0 {
            return self;
        }
        let (s, co) = deg.to_radians().sin_cos();
        let d = self.sub(c);
        Pt::new(c.x + d.x * co - d.y * s, c.y + d.x * s + d.y * co)
    }
}

/// An axis aligned rectangle; `w` and `h` are never negative once
/// normalised.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> RectF {
        RectF { x, y, w, h }
    }
    pub fn from_points(a: Pt, b: Pt) -> RectF {
        RectF::new(
            a.x.min(b.x),
            a.y.min(b.y),
            (a.x - b.x).abs(),
            (a.y - b.y).abs(),
        )
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> Pt {
        Pt::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, p: Pt) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }
    pub fn inflate(&self, d: f32) -> RectF {
        RectF::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    pub fn union(&self, o: &RectF) -> RectF {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        RectF::new(
            x,
            y,
            self.right().max(o.right()) - x,
            self.bottom().max(o.bottom()) - y,
        )
    }
    pub fn intersect(&self, o: &RectF) -> Option<RectF> {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        (r > x && b > y).then(|| RectF::new(x, y, r - x, b - y))
    }
    pub fn translate(&self, d: Pt) -> RectF {
        RectF::new(self.x + d.x, self.y + d.y, self.w, self.h)
    }
    /// Bounds of `points`, or an empty rectangle at the origin.
    pub fn bounds_of(points: impl IntoIterator<Item = Pt>) -> RectF {
        let mut it = points.into_iter();
        let Some(f) = it.next() else {
            return RectF::default();
        };
        let (mut x0, mut y0, mut x1, mut y1) = (f.x, f.y, f.x, f.y);
        for p in it {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        RectF::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// Straight (not premultiplied) sRGB colour with alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(v: u32) -> Rgba {
        Rgba {
            r: (v >> 16) as u8,
            g: (v >> 8) as u8,
            b: v as u8,
            a: 255,
        }
    }
    pub const fn with_alpha(self, a: u8) -> Rgba {
        Rgba { a, ..self }
    }
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    pub const BLACK: Rgba = Rgba::rgb(0x000000);
    pub const WHITE: Rgba = Rgba::rgb(0xFFFFFF);
    /// Parses `#RRGGBB` or `#AARRGGBB`.
    pub fn parse(s: &str) -> Option<Rgba> {
        let h = s.strip_prefix('#')?;
        let v = u32::from_str_radix(h, 16).ok()?;
        match h.len() {
            6 => Some(Rgba::rgb(v)),
            8 => Some(Rgba::rgb(v & 0xFFFFFF).with_alpha((v >> 24) as u8)),
            _ => None,
        }
    }
    pub fn hex(&self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.a, self.r, self.g, self.b)
        }
    }
}

/// Distance from `p` to the segment `a`-`b`.
pub fn dist_to_segment(p: Pt, a: Pt, b: Pt) -> f32 {
    let ab = b.sub(a);
    let l2 = ab.x * ab.x + ab.y * ab.y;
    if l2 <= f32::EPSILON {
        return p.dist(a);
    }
    let t = ((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2;
    let t = t.clamp(0.0, 1.0);
    p.dist(a.add(ab.scale(t)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_ops() {
        let r = RectF::from_points(Pt::new(10.0, 20.0), Pt::new(0.0, 5.0));
        assert_eq!(r, RectF::new(0.0, 5.0, 10.0, 15.0));
        assert!(r.contains(Pt::new(5.0, 10.0)));
        assert!(!r.contains(Pt::new(11.0, 10.0)));
        assert_eq!(
            r.intersect(&RectF::new(5.0, 0.0, 100.0, 10.0)),
            Some(RectF::new(5.0, 5.0, 5.0, 5.0))
        );
        assert_eq!(r.intersect(&RectF::new(50.0, 0.0, 1.0, 1.0)), None);
        assert_eq!(
            RectF::bounds_of([Pt::new(1.0, 2.0), Pt::new(-1.0, 4.0)]),
            RectF::new(-1.0, 2.0, 2.0, 2.0)
        );
    }

    #[test]
    fn rotation_is_clockwise_on_screen() {
        let p = Pt::new(1.0, 0.0).rotate_around(Pt::default(), 90.0);
        assert!((p.x).abs() < 1e-5 && (p.y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn colours() {
        assert_eq!(
            Rgba::parse("#FF0080"),
            Some(Rgba {
                r: 255,
                g: 0,
                b: 128,
                a: 255
            })
        );
        assert_eq!(
            Rgba::parse("#80FFFFFF"),
            Some(Rgba {
                r: 255,
                g: 255,
                b: 255,
                a: 128
            })
        );
        assert_eq!(Rgba::parse("FF0080"), None);
        assert_eq!(Rgba::rgb(0x123456).hex(), "#123456");
    }

    #[test]
    fn segment_distance() {
        let (a, b) = (Pt::new(0.0, 0.0), Pt::new(10.0, 0.0));
        assert_eq!(dist_to_segment(Pt::new(5.0, 3.0), a, b), 3.0);
        assert_eq!(dist_to_segment(Pt::new(-4.0, 3.0), a, b), 5.0);
        assert_eq!(dist_to_segment(Pt::new(1.0, 1.0), a, a), 2f32.sqrt());
    }
}
