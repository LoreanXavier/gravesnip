//! Shapes (rectangle, oval, line, arrow, emoji) and text boxes share one
//! adorner: a box that can be moved, resized from 8 handles and rotated
//! from a handle above it. Lines and arrows have two end handles instead.

use super::{dist_to_segment, Pt, RectF, Rgba};

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Rectangle,
    Oval,
    Line,
    Arrow,
    /// An emoji drawn with the colour emoji font.
    Emoji(String),
}

impl Kind {
    pub fn is_linear(&self) -> bool {
        matches!(self, Kind::Line | Kind::Arrow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    Rotate,
    /// Line/arrow start and end points.
    Start,
    End,
    /// Inside the shape: move.
    Body,
}

/// A rotatable box. For lines and arrows `a` and `b` are the end points;
/// for everything else they are opposite corners of the unrotated box.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Frame {
    pub a: Pt,
    pub b: Pt,
    /// Degrees, clockwise, around the centre.
    pub rot: f32,
}

impl Frame {
    pub fn new(a: Pt, b: Pt) -> Frame {
        Frame { a, b, rot: 0.0 }
    }
    pub fn rect(&self) -> RectF {
        RectF::from_points(self.a, self.b)
    }
    pub fn center(&self) -> Pt {
        self.rect().center()
    }
    /// Maps a point from image space into the unrotated frame.
    pub fn to_local(&self, p: Pt) -> Pt {
        p.rotate_around(self.center(), -self.rot)
    }
    pub fn to_world(&self, p: Pt) -> Pt {
        p.rotate_around(self.center(), self.rot)
    }
    /// The four corners in image space, clockwise from top left.
    pub fn corners(&self) -> [Pt; 4] {
        let r = self.rect();
        [
            Pt::new(r.x, r.y),
            Pt::new(r.right(), r.y),
            Pt::new(r.right(), r.bottom()),
            Pt::new(r.x, r.bottom()),
        ]
        .map(|p| self.to_world(p))
    }
    pub fn bounds(&self) -> RectF {
        RectF::bounds_of(self.corners())
    }
    pub fn translate(&mut self, d: Pt) {
        self.a = self.a.add(d);
        self.b = self.b.add(d);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    pub frame: Frame,
    /// Outline (or line) colour; alpha carries the opacity slider.
    pub outline: Rgba,
    /// Fill colour; transparent means no fill.
    pub fill: Rgba,
    /// Outline width in image pixels.
    pub width: f32,
}

/// Distance (in view pixels) between the box top and the rotate handle.
pub const ROTATE_OFFSET: f32 = 28.0;
/// Visual handle size and hit radius, in view pixels.
pub const HANDLE_HIT: f32 = 12.0;
pub const MIN_SIZE: f32 = 4.0;

/// Handle positions of a frame in image space. `zoom` converts the fixed
/// view-pixel offsets of the rotate handle.
pub fn handles(f: &Frame, linear: bool, zoom: f32) -> Vec<(Handle, Pt)> {
    if linear {
        return vec![(Handle::Start, f.a), (Handle::End, f.b)];
    }
    let r = f.rect();
    let c = r.center();
    let local = [
        (Handle::NW, Pt::new(r.x, r.y)),
        (Handle::N, Pt::new(c.x, r.y)),
        (Handle::NE, Pt::new(r.right(), r.y)),
        (Handle::E, Pt::new(r.right(), c.y)),
        (Handle::SE, Pt::new(r.right(), r.bottom())),
        (Handle::S, Pt::new(c.x, r.bottom())),
        (Handle::SW, Pt::new(r.x, r.bottom())),
        (Handle::W, Pt::new(r.x, c.y)),
        (
            Handle::Rotate,
            Pt::new(c.x, r.y - ROTATE_OFFSET / zoom.max(0.01)),
        ),
    ];
    local.iter().map(|(h, p)| (*h, f.to_world(*p))).collect()
}

/// The handle under `p` (image space), if any.
pub fn hit_handle(f: &Frame, linear: bool, p: Pt, zoom: f32) -> Option<Handle> {
    let tol = HANDLE_HIT / zoom.max(0.01);
    handles(f, linear, zoom)
        .into_iter()
        .filter(|(_, hp)| hp.dist(p) <= tol)
        .min_by(|a, b| a.1.dist(p).total_cmp(&b.1.dist(p)))
        .map(|(h, _)| h)
}

/// Applies a handle drag from `from` to `to` (image space) to `start`, the
/// frame as it was when the drag began. `keep_ratio` (Shift) keeps the
/// aspect ratio for corner handles and snaps rotation and line angles to 15
/// degree steps.
pub fn drag(start: &Frame, h: Handle, from: Pt, to: Pt, keep_ratio: bool) -> Frame {
    let mut f = *start;
    match h {
        Handle::Body => f.translate(to.sub(from)),
        Handle::Start | Handle::End => {
            let fixed = if h == Handle::Start { start.b } else { start.a };
            let mut p = to;
            if keep_ratio {
                p = snap_angle(fixed, p, 15.0);
            }
            if h == Handle::Start {
                f.a = p;
            } else {
                f.b = p;
            }
        }
        Handle::Rotate => {
            let c = start.center();
            let ang = |p: Pt| (p.y - c.y).atan2(p.x - c.x).to_degrees();
            let mut r = start.rot + ang(to) - ang(from);
            if keep_ratio {
                r = (r / 15.0).round() * 15.0;
            }
            f.rot = r.rem_euclid(360.0);
        }
        _ => {
            let r = start.rect();
            let p = start.to_local(to);
            let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.right(), r.bottom());
            let (west, east, north, south) = (
                matches!(h, Handle::W | Handle::NW | Handle::SW),
                matches!(h, Handle::E | Handle::NE | Handle::SE),
                matches!(h, Handle::N | Handle::NW | Handle::NE),
                matches!(h, Handle::S | Handle::SW | Handle::SE),
            );
            if west {
                x0 = p.x.min(x1 - MIN_SIZE);
            }
            if east {
                x1 = p.x.max(x0 + MIN_SIZE);
            }
            if north {
                y0 = p.y.min(y1 - MIN_SIZE);
            }
            if south {
                y1 = p.y.max(y0 + MIN_SIZE);
            }
            if keep_ratio && (west || east) && (north || south) && r.w > 0.0 && r.h > 0.0 {
                let ratio = r.w / r.h;
                let (w, hh) = (x1 - x0, y1 - y0);
                if w / hh > ratio {
                    let nw = hh * ratio;
                    if west {
                        x0 = x1 - nw;
                    } else {
                        x1 = x0 + nw;
                    }
                } else {
                    let nh = w / ratio;
                    if north {
                        y0 = y1 - nh;
                    } else {
                        y1 = y0 + nh;
                    }
                }
            }
            // The new box in the old local frame; keep the edges that did
            // not move fixed in image space by moving the centre.
            let local = RectF::new(x0, y0, x1 - x0, y1 - y0);
            let c = start.to_world(local.center());
            f.a = Pt::new(c.x - local.w / 2.0, c.y - local.h / 2.0);
            f.b = Pt::new(c.x + local.w / 2.0, c.y + local.h / 2.0);
        }
    }
    f
}

/// Moves `p` so the line from `fixed` to it is a multiple of `step` degrees.
pub fn snap_angle(fixed: Pt, p: Pt, step: f32) -> Pt {
    let d = p.sub(fixed);
    let len = d.len();
    let a = (d.y.atan2(d.x).to_degrees() / step).round() * step;
    let (s, c) = a.to_radians().sin_cos();
    Pt::new(fixed.x + len * c, fixed.y + len * s)
}

impl Shape {
    pub fn bounds(&self) -> RectF {
        if self.kind.is_linear() {
            RectF::from_points(self.frame.a, self.frame.b).inflate(self.width * 2.0 + 2.0)
        } else {
            self.frame.bounds().inflate(self.width / 2.0)
        }
    }

    /// True when `p` (image space) is on the shape: on its outline for
    /// unfilled shapes, anywhere inside for filled ones and emoji.
    pub fn hit(&self, p: Pt, tol: f32) -> bool {
        let half = self.width / 2.0 + tol;
        match &self.kind {
            Kind::Line | Kind::Arrow => {
                dist_to_segment(p, self.frame.a, self.frame.b) <= half.max(4.0)
            }
            Kind::Emoji(_) => self
                .frame
                .rect()
                .inflate(tol)
                .contains(self.frame.to_local(p)),
            Kind::Rectangle => {
                let r = self.frame.rect();
                let l = self.frame.to_local(p);
                if self.fill.a > 0 && r.contains(l) {
                    return true;
                }
                r.inflate(half).contains(l) && !r.inflate(-half).contains(l)
            }
            Kind::Oval => {
                let r = self.frame.rect();
                let l = self.frame.to_local(p);
                let c = r.center();
                let e = |rx: f32, ry: f32| {
                    if rx <= 0.0 || ry <= 0.0 {
                        return f32::INFINITY;
                    }
                    ((l.x - c.x) / rx).powi(2) + ((l.y - c.y) / ry).powi(2)
                };
                let (rx, ry) = (r.w / 2.0, r.h / 2.0);
                let inside_outer = e(rx + half, ry + half) <= 1.0;
                if self.fill.a > 0 {
                    return inside_outer;
                }
                inside_outer && e(rx - half, ry - half) > 1.0
            }
        }
    }
}

/// The three points of an arrow head at `b`, for a shaft from `a`.
pub fn arrow_head(a: Pt, b: Pt, width: f32) -> [Pt; 3] {
    let d = b.sub(a);
    let len = d.len().max(1e-3);
    let u = d.scale(1.0 / len);
    let n = Pt::new(-u.y, u.x);
    let head = (width * 3.0 + 6.0).min(len * 0.6).max(width * 1.5);
    let base = b.sub(u.scale(head));
    [
        base.add(n.scale(head * 0.6)),
        b,
        base.sub(n.scale(head * 0.6)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x0: f32, y0: f32, x1: f32, y1: f32) -> Frame {
        Frame::new(Pt::new(x0, y0), Pt::new(x1, y1))
    }

    fn close(a: Pt, b: Pt) -> bool {
        a.dist(b) < 1e-3
    }

    #[test]
    fn handles_of_unrotated_box() {
        let f = frame(0.0, 0.0, 100.0, 50.0);
        let hs = handles(&f, false, 1.0);
        assert_eq!(hs.len(), 9);
        assert!(close(
            hs.iter().find(|h| h.0 == Handle::SE).unwrap().1,
            Pt::new(100.0, 50.0)
        ));
        assert!(close(
            hs.iter().find(|h| h.0 == Handle::Rotate).unwrap().1,
            Pt::new(50.0, -ROTATE_OFFSET)
        ));
        assert_eq!(
            hit_handle(&f, false, Pt::new(98.0, 52.0), 1.0),
            Some(Handle::SE)
        );
        assert_eq!(hit_handle(&f, false, Pt::new(50.0, 25.0), 1.0), None);
        // At 2x zoom the rotate handle sits half as far in image pixels.
        let r2 = handles(&f, false, 2.0)
            .into_iter()
            .find(|h| h.0 == Handle::Rotate)
            .unwrap()
            .1;
        assert!(close(r2, Pt::new(50.0, -ROTATE_OFFSET / 2.0)));
    }

    #[test]
    fn resize_keeps_opposite_corner() {
        let f = frame(0.0, 0.0, 100.0, 50.0);
        let g = drag(
            &f,
            Handle::SE,
            Pt::new(100.0, 50.0),
            Pt::new(150.0, 80.0),
            false,
        );
        assert_eq!(g.rect(), RectF::new(0.0, 0.0, 150.0, 80.0));
        // Rotated 90 degrees: the NW corner in image space stays put.
        let mut r = f;
        r.rot = 90.0;
        let nw_before = r.corners()[0];
        let se = r.corners()[2];
        let g = drag(&r, Handle::SE, se, se.add(Pt::new(-10.0, 20.0)), false);
        assert!(
            close(g.corners()[0], nw_before),
            "{:?} vs {:?}",
            g.corners()[0],
            nw_before
        );
        assert!(
            (g.rect().w - 120.0).abs() < 1e-3 && (g.rect().h - 60.0).abs() < 1e-3,
            "{:?}",
            g.rect()
        );
    }

    #[test]
    fn resize_has_minimum_and_ratio() {
        let f = frame(0.0, 0.0, 100.0, 50.0);
        let g = drag(
            &f,
            Handle::E,
            Pt::new(100.0, 25.0),
            Pt::new(-500.0, 25.0),
            false,
        );
        assert_eq!(g.rect().w, MIN_SIZE);
        let g = drag(
            &f,
            Handle::SE,
            Pt::new(100.0, 50.0),
            Pt::new(300.0, 60.0),
            true,
        );
        let r = g.rect();
        assert!((r.w / r.h - 2.0).abs() < 1e-3, "{r:?}");
    }

    #[test]
    fn rotate_and_snap() {
        let f = frame(0.0, 0.0, 100.0, 100.0);
        let g = drag(
            &f,
            Handle::Rotate,
            Pt::new(50.0, -30.0),
            Pt::new(130.0, 50.0),
            false,
        );
        assert!((g.rot - 90.0).abs() < 1e-3, "{}", g.rot);
        let g = drag(
            &f,
            Handle::Rotate,
            Pt::new(50.0, -30.0),
            Pt::new(60.0, -30.0),
            true,
        );
        assert!(g.rot == 15.0 || g.rot == 0.0, "{}", g.rot);
        let p = snap_angle(Pt::new(0.0, 0.0), Pt::new(10.0, 1.0), 15.0);
        assert!(close(p, Pt::new(10.0499, 0.0)) || p.y.abs() < 1e-3);
    }

    #[test]
    fn move_and_endpoints() {
        let f = frame(0.0, 0.0, 10.0, 10.0);
        let g = drag(
            &f,
            Handle::Body,
            Pt::new(1.0, 1.0),
            Pt::new(6.0, 4.0),
            false,
        );
        assert_eq!(g.a, Pt::new(5.0, 3.0));
        let g = drag(
            &f,
            Handle::End,
            Pt::new(10.0, 10.0),
            Pt::new(20.0, 2.0),
            false,
        );
        assert_eq!(g.b, Pt::new(20.0, 2.0));
        assert_eq!(g.a, f.a);
    }

    #[test]
    fn hit_tests() {
        let mut s = Shape {
            kind: Kind::Rectangle,
            frame: frame(0.0, 0.0, 100.0, 100.0),
            outline: Rgba::BLACK,
            fill: Rgba::TRANSPARENT,
            width: 4.0,
        };
        assert!(s.hit(Pt::new(1.0, 50.0), 2.0));
        assert!(!s.hit(Pt::new(50.0, 50.0), 2.0));
        s.fill = Rgba::WHITE;
        assert!(s.hit(Pt::new(50.0, 50.0), 2.0));
        s.kind = Kind::Oval;
        s.fill = Rgba::TRANSPARENT;
        assert!(s.hit(Pt::new(100.0, 50.0), 2.0));
        assert!(!s.hit(Pt::new(50.0, 50.0), 2.0));
        assert!(!s.hit(Pt::new(2.0, 2.0), 2.0));
        s.kind = Kind::Line;
        assert!(s.hit(Pt::new(50.0, 51.0), 2.0));
        assert!(!s.hit(Pt::new(50.0, 70.0), 2.0));
    }

    #[test]
    fn arrow_head_points_at_end() {
        let h = arrow_head(Pt::new(0.0, 0.0), Pt::new(100.0, 0.0), 4.0);
        assert_eq!(h[1], Pt::new(100.0, 0.0));
        assert!(h[0].x < 100.0 && h[0].y > 0.0 && h[2].y < 0.0);
    }
}
