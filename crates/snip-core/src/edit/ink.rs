//! Pen and highlighter strokes: point filtering, Catmull-Rom smoothing and
//! hit testing for the stroke eraser.

use super::{dist_to_segment, Pt, RectF, Rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    /// Round tip, drawn opaque on top.
    Pen,
    /// Flat tip, darkens what is under it like a marker.
    Highlighter,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub tip: Tip,
    pub color: Rgba,
    /// Width in image pixels.
    pub width: f32,
    /// Raw input points, already filtered.
    pub points: Vec<Pt>,
}

impl Stroke {
    pub fn new(tip: Tip, color: Rgba, width: f32, start: Pt) -> Stroke {
        Stroke {
            tip,
            color,
            width,
            points: vec![start],
        }
    }

    /// Adds an input point unless it is too close to the previous one
    /// (filters jitter and keeps the path small).
    pub fn add(&mut self, p: Pt) -> bool {
        let min = (self.width * 0.1).clamp(0.5, 2.0);
        match self.points.last() {
            Some(l) if l.dist(p) < min => false,
            _ => {
                self.points.push(p);
                true
            }
        }
    }

    /// The path to draw: Catmull-Rom through the input points.
    pub fn smoothed(&self) -> Vec<Pt> {
        smooth(&self.points, 6)
    }

    pub fn bounds(&self) -> RectF {
        RectF::bounds_of(self.points.iter().copied()).inflate(self.width / 2.0)
    }

    /// True when `p` is within `radius` of the drawn stroke.
    pub fn hit(&self, p: Pt, radius: f32) -> bool {
        let r = radius + self.width / 2.0;
        if !self.bounds().inflate(radius).contains(p) {
            return false;
        }
        let pts = self.smoothed();
        if pts.len() == 1 {
            return pts[0].dist(p) <= r;
        }
        pts.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= r)
    }

    pub fn translate(&mut self, d: Pt) {
        for p in &mut self.points {
            *p = p.add(d);
        }
    }
}

/// Centripetal Catmull-Rom spline through `pts`, `steps` segments between
/// each pair of input points. Passes through every input point.
pub fn smooth(pts: &[Pt], steps: usize) -> Vec<Pt> {
    if pts.len() < 3 || steps < 2 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() * steps);
    let n = pts.len();
    for i in 0..n - 1 {
        let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = if i + 2 < n { pts[i + 2] } else { pts[n - 1] };
        out.push(p1);
        for s in 1..steps {
            out.push(catmull_rom(p0, p1, p2, p3, s as f32 / steps as f32));
        }
    }
    out.push(pts[n - 1]);
    out
}

fn catmull_rom(p0: Pt, p1: Pt, p2: Pt, p3: Pt, t: f32) -> Pt {
    // Centripetal parameterisation (alpha 0.5) avoids loops and cusps.
    let knot = |a: Pt, b: Pt, t: f32| t + a.dist(b).sqrt().max(1e-4);
    let t0 = 0.0;
    let t1 = knot(p0, p1, t0);
    let t2 = knot(p1, p2, t1);
    let t3 = knot(p2, p3, t2);
    let tt = t1 + (t2 - t1) * t;
    let lerp = |a: Pt, b: Pt, ta: f32, tb: f32| {
        let d = tb - ta;
        if d.abs() < 1e-6 {
            a
        } else {
            a.scale((tb - tt) / d).add(b.scale((tt - ta) / d))
        }
    };
    let a1 = lerp(p0, p1, t0, t1);
    let a2 = lerp(p1, p2, t1, t2);
    let a3 = lerp(p2, p3, t2, t3);
    let b1 = lerp(a1, a2, t0, t2);
    let b2 = lerp(a2, a3, t1, t3);
    lerp(b1, b2, t1, t2)
}

/// Pen and highlighter widths offered by the size slider, in pixels at
/// 100% zoom: 1..=24 for pens, 4..=40 for highlighters (our choice; see
/// docs/decisions/editor.md).
pub fn clamp_width(tip: Tip, w: f32) -> f32 {
    match tip {
        Tip::Pen => w.clamp(1.0, 24.0),
        Tip::Highlighter => w.clamp(4.0, 40.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_passes_through_inputs() {
        let pts = [
            Pt::new(0.0, 0.0),
            Pt::new(10.0, 10.0),
            Pt::new(20.0, 0.0),
            Pt::new(30.0, 10.0),
        ];
        let s = smooth(&pts, 5);
        assert_eq!(s.len(), 3 * 5 + 1);
        for (i, p) in pts.iter().enumerate() {
            assert_eq!(s[i * 5], *p);
        }
        // The curve between two inputs stays near them.
        let mid = s[5 + 2];
        assert!(
            mid.x > 10.0 && mid.x < 20.0 && mid.y > 0.0 && mid.y <= 12.0,
            "{mid:?}"
        );
    }

    #[test]
    fn short_input_is_unchanged() {
        let pts = [Pt::new(0.0, 0.0), Pt::new(1.0, 1.0)];
        assert_eq!(smooth(&pts, 8), pts.to_vec());
    }

    #[test]
    fn duplicate_points_do_not_produce_nan() {
        let pts = [Pt::new(1.0, 1.0); 4];
        assert!(smooth(&pts, 4)
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite()));
    }

    #[test]
    fn filter_and_hit() {
        let mut s = Stroke::new(Tip::Pen, Rgba::BLACK, 4.0, Pt::new(0.0, 0.0));
        assert!(!s.add(Pt::new(0.1, 0.0)));
        assert!(s.add(Pt::new(50.0, 0.0)));
        assert!(s.add(Pt::new(100.0, 0.0)));
        assert!(s.hit(Pt::new(50.0, 3.0), 2.0));
        assert!(!s.hit(Pt::new(50.0, 10.0), 2.0));
        assert!(!s.hit(Pt::new(200.0, 0.0), 2.0));
        let b = s.bounds();
        assert_eq!(b, RectF::new(-2.0, -2.0, 104.0, 4.0));
    }
}
