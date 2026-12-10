//! The ruler and protractor stencils: ink drawn near their edge snaps to it.

use super::{Pt, RectF};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ruler {
    /// Centre, image space.
    pub center: Pt,
    /// Clockwise degrees.
    pub angle: f32,
    pub protractor: bool,
}

impl Ruler {
    pub const LENGTH: f32 = 800.0;
    pub const WIDTH: f32 = 80.0;
    pub const RADIUS: f32 = 160.0;

    pub fn new(center: Pt, protractor: bool) -> Ruler {
        Ruler {
            center,
            angle: if protractor { 0.0 } else { -45.0 },
            protractor,
        }
    }

    /// The straight edge ink snaps to: the ruler's top edge.
    pub fn edge(&self) -> (Pt, Pt) {
        let c = self.center;
        let h = Ruler::LENGTH / 2.0;
        let y = c.y - Ruler::WIDTH / 2.0;
        (
            Pt::new(c.x - h, y).rotate_around(c, self.angle),
            Pt::new(c.x + h, y).rotate_around(c, self.angle),
        )
    }

    pub fn contains(&self, p: Pt) -> bool {
        if self.protractor {
            return p.dist(self.center) <= Ruler::RADIUS;
        }
        let l = p.rotate_around(self.center, -self.angle);
        RectF::new(
            self.center.x - Ruler::LENGTH / 2.0,
            self.center.y - Ruler::WIDTH / 2.0,
            Ruler::LENGTH,
            Ruler::WIDTH,
        )
        .contains(l)
    }

    /// Moves a point within `tol` of the edge onto it.
    pub fn snap(&self, p: Pt, tol: f32) -> Option<Pt> {
        if self.protractor {
            let d = p.sub(self.center);
            let len = d.len();
            if (len - Ruler::RADIUS).abs() <= tol && len > 0.0 {
                return Some(self.center.add(d.scale(Ruler::RADIUS / len)));
            }
            return None;
        }
        let (a, b) = self.edge();
        let ab = b.sub(a);
        let l2 = ab.x * ab.x + ab.y * ab.y;
        let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2).clamp(0.0, 1.0);
        let q = a.add(ab.scale(t));
        (q.dist(p) <= tol).then_some(q)
    }

    /// Projects any point onto the edge line (used once a stroke started
    /// on the edge, so it follows it).
    pub fn project(&self, p: Pt) -> Pt {
        if self.protractor {
            let d = p.sub(self.center);
            let len = d.len().max(1e-3);
            return self.center.add(d.scale(Ruler::RADIUS / len));
        }
        let (a, b) = self.edge();
        let ab = b.sub(a);
        let l2 = ab.x * ab.x + ab.y * ab.y;
        let t = ((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2;
        a.add(ab.scale(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_edge() {
        let r = Ruler {
            center: Pt::new(500.0, 500.0),
            angle: 0.0,
            protractor: false,
        };
        let s = r.snap(Pt::new(520.0, 455.0), 8.0).unwrap();
        assert_eq!(s, Pt::new(520.0, 460.0));
        assert!(r.snap(Pt::new(520.0, 400.0), 8.0).is_none());
        assert!(r.contains(Pt::new(500.0, 520.0)));
        assert!(!r.contains(Pt::new(500.0, 560.0)));
        assert_eq!(r.project(Pt::new(10.0, 0.0)), Pt::new(10.0, 460.0));
    }

    #[test]
    fn protractor_arc() {
        let r = Ruler {
            center: Pt::new(0.0, 0.0),
            angle: 0.0,
            protractor: true,
        };
        let s = r.snap(Pt::new(165.0, 0.0), 8.0).unwrap();
        assert!((s.x - 160.0).abs() < 1e-3);
        assert!(r.snap(Pt::new(100.0, 0.0), 8.0).is_none());
    }
}
