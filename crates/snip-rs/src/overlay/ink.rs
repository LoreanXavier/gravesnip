//! Quick markup ink: a small, self-contained stroke model with undo/redo.
//! Coordinates are physical virtual-desktop pixels. Drawing lives in the
//! overlay; this file is pure and unit tested.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Square,
    Oval,
    Line,
    Arrow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Highlighter,
    Eraser,
    Shape(ShapeKind),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stroke {
    /// Pen or highlighter. `color` is 0xAARRGGBB, `width` in px.
    Free {
        pts: Vec<(f32, f32)>,
        color: u32,
        width: f32,
        highlighter: bool,
    },
    Shape {
        kind: ShapeKind,
        a: (f32, f32),
        b: (f32, f32),
        color: u32,
        width: f32,
    },
}

impl Stroke {
    pub fn width(&self) -> f32 {
        match self {
            Stroke::Free { width, .. } | Stroke::Shape { width, .. } => *width,
        }
    }

    /// Distance from `p` to the drawn line of the stroke.
    pub fn distance(&self, p: (f32, f32)) -> f32 {
        match self {
            Stroke::Free { pts, .. } => match pts.len() {
                0 => f32::MAX,
                1 => dist(p, pts[0]),
                _ => pts
                    .windows(2)
                    .map(|s| seg_dist(p, s[0], s[1]))
                    .fold(f32::MAX, f32::min),
            },
            Stroke::Shape { kind, a, b, .. } => match kind {
                ShapeKind::Line | ShapeKind::Arrow => seg_dist(p, *a, *b),
                ShapeKind::Square => {
                    let (c, d) = ((b.0, a.1), (a.0, b.1));
                    [
                        seg_dist(p, *a, c),
                        seg_dist(p, c, *b),
                        seg_dist(p, *b, d),
                        seg_dist(p, d, *a),
                    ]
                    .into_iter()
                    .fold(f32::MAX, f32::min)
                }
                ShapeKind::Oval => {
                    let (cx, cy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                    let (rx, ry) = (
                        ((b.0 - a.0) / 2.0).abs().max(0.5),
                        ((b.1 - a.1) / 2.0).abs().max(0.5),
                    );
                    // Distance along the ray from the centre: good enough to
                    // erase by touching the outline.
                    let (dx, dy) = (p.0 - cx, p.1 - cy);
                    let r = ((dx / rx).powi(2) + (dy / ry).powi(2)).sqrt();
                    if r == 0.0 {
                        return rx.min(ry);
                    }
                    let len = (dx * dx + dy * dy).sqrt();
                    (len - len / r).abs()
                }
            },
        }
    }
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let l2 = vx * vx + vy * vy;
    if l2 == 0.0 {
        return dist(p, a);
    }
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / l2).clamp(0.0, 1.0);
    dist(p, (a.0 + t * vx, a.1 + t * vy))
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Add(Stroke),
    Erase(usize, Stroke),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ink {
    pub strokes: Vec<Stroke>,
    undo: Vec<Op>,
    redo: Vec<Op>,
}

impl Ink {
    pub fn add(&mut self, s: Stroke) {
        self.strokes.push(s.clone());
        self.undo.push(Op::Add(s));
        self.redo.clear();
    }

    /// Stroke eraser: removes the topmost stroke within `tol` px of `p`
    /// (plus half its width). Returns true if one was removed.
    pub fn erase_at(&mut self, p: (f32, f32), tol: f32) -> bool {
        let hit = self
            .strokes
            .iter()
            .rposition(|s| s.distance(p) <= tol + s.width() / 2.0);
        match hit {
            Some(i) => {
                let s = self.strokes.remove(i);
                self.undo.push(Op::Erase(i, s));
                self.redo.clear();
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(op) = self.undo.pop() else {
            return false;
        };
        match &op {
            Op::Add(_) => {
                self.strokes.pop();
            }
            Op::Erase(i, s) => self.strokes.insert((*i).min(self.strokes.len()), s.clone()),
        }
        self.redo.push(op);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(op) = self.redo.pop() else {
            return false;
        };
        match &op {
            Op::Add(s) => self.strokes.push(s.clone()),
            Op::Erase(i, _) => {
                if *i < self.strokes.len() {
                    self.strokes.remove(*i);
                }
            }
        }
        self.undo.push(op);
        true
    }

    pub fn clear(&mut self) {
        *self = Ink::default();
    }

    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }
}

/// The two short lines of an arrow head at `b`, pointing away from `a`.
/// `len` is the length of each line in px.
pub fn arrow_head(a: (f32, f32), b: (f32, f32), len: f32) -> [((f32, f32), (f32, f32)); 2] {
    let ang = (b.1 - a.1).atan2(b.0 - a.0);
    let spread = 0.5f32; // about 29 degrees each side
    let l = |da: f32| (b.0 - len * (ang + da).cos(), b.1 - len * (ang + da).sin());
    [(b, l(spread)), (b, l(-spread))]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pen(pts: &[(f32, f32)]) -> Stroke {
        Stroke::Free {
            pts: pts.to_vec(),
            color: 0xFFFF0000,
            width: 4.0,
            highlighter: false,
        }
    }

    #[test]
    fn undo_redo_add() {
        let mut ink = Ink::default();
        ink.add(pen(&[(0.0, 0.0), (10.0, 0.0)]));
        ink.add(pen(&[(0.0, 10.0), (10.0, 10.0)]));
        assert_eq!(ink.strokes.len(), 2);
        assert!(ink.undo());
        assert_eq!(ink.strokes.len(), 1);
        assert!(ink.redo());
        assert_eq!(ink.strokes.len(), 2);
        assert!(!ink.redo());
        // A new stroke drops the redo history.
        ink.undo();
        ink.add(pen(&[(5.0, 5.0)]));
        assert!(!ink.can_redo());
    }

    #[test]
    fn erase_and_undo_restores_order() {
        let mut ink = Ink::default();
        ink.add(pen(&[(0.0, 0.0), (100.0, 0.0)]));
        ink.add(pen(&[(0.0, 50.0), (100.0, 50.0)]));
        ink.add(pen(&[(0.0, 100.0), (100.0, 100.0)]));
        assert!(!ink.erase_at((50.0, 25.0), 4.0));
        assert!(ink.erase_at((50.0, 51.0), 4.0));
        assert_eq!(ink.strokes.len(), 2);
        ink.undo();
        assert_eq!(ink.strokes[1], pen(&[(0.0, 50.0), (100.0, 50.0)]));
        ink.redo();
        assert_eq!(ink.strokes.len(), 2);
    }

    #[test]
    fn shape_distances() {
        let sq = Stroke::Shape {
            kind: ShapeKind::Square,
            a: (0.0, 0.0),
            b: (100.0, 50.0),
            color: 0,
            width: 2.0,
        };
        assert!(sq.distance((50.0, 0.0)) < 0.01);
        assert!((sq.distance((50.0, 25.0)) - 25.0).abs() < 0.01);
        let ov = Stroke::Shape {
            kind: ShapeKind::Oval,
            a: (0.0, 0.0),
            b: (100.0, 100.0),
            color: 0,
            width: 2.0,
        };
        assert!(ov.distance((100.0, 50.0)) < 0.01);
        assert!((ov.distance((50.0, 50.0)) - 50.0).abs() < 0.01);
        let ln = Stroke::Shape {
            kind: ShapeKind::Arrow,
            a: (0.0, 0.0),
            b: (10.0, 0.0),
            color: 0,
            width: 2.0,
        };
        assert!((ln.distance((15.0, 0.0)) - 5.0).abs() < 0.01);
    }

    #[test]
    fn arrow_head_points_back() {
        let [(p, q), (_, r)] = arrow_head((0.0, 0.0), (100.0, 0.0), 10.0);
        assert_eq!(p, (100.0, 0.0));
        assert!(q.0 < 100.0 && r.0 < 100.0);
        assert!((q.1 + r.1).abs() < 0.001);
    }
}
