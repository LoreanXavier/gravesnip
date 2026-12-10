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
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Look of a text box; applies to all of its text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub family: &'static str,
    /// Font size in px.
    pub size: f32,
    /// 0xAARRGGBB.
    pub color: u32,
    /// Highlight behind the text, 0xAARRGGBB; 0 for none.
    pub bg: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: Align,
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
    /// Text box with its top-left at `at`; `ext` is its laid out size in
    /// px (measured by the overlay, which owns the fonts).
    Text {
        at: (f32, f32),
        text: String,
        style: TextStyle,
        ext: (f32, f32),
    },
}

impl Stroke {
    pub fn width(&self) -> f32 {
        match self {
            Stroke::Free { width, .. } | Stroke::Shape { width, .. } => *width,
            Stroke::Text { .. } => 0.0,
        }
    }

    /// Distance from `p` to the drawn line of the stroke.
    pub fn distance(&self, p: (f32, f32)) -> f32 {
        match self {
            Stroke::Text { at, ext, .. } => {
                let dx = (at.0 - p.0).max(p.0 - (at.0 + ext.0)).max(0.0);
                let dy = (at.1 - p.1).max(p.1 - (at.1 + ext.1)).max(0.0);
                (dx * dx + dy * dy).sqrt()
            }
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
    /// Stroke `0` changed from `1` to `2` (an edited text box).
    Replace(usize, Stroke, Stroke),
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

    /// Topmost text box containing `p` (within `tol` px).
    pub fn text_at(&self, p: (f32, f32), tol: f32) -> Option<usize> {
        self.strokes
            .iter()
            .rposition(|s| matches!(s, Stroke::Text { .. }) && s.distance(p) <= tol)
    }

    /// Replaces stroke `i` (an edited text box) as one undo step.
    pub fn replace(&mut self, i: usize, s: Stroke) {
        if i >= self.strokes.len() || self.strokes[i] == s {
            return;
        }
        let old = std::mem::replace(&mut self.strokes[i], s.clone());
        self.undo.push(Op::Replace(i, old, s));
        self.redo.clear();
    }

    /// Removes stroke `i` as one undo step.
    pub fn remove(&mut self, i: usize) {
        if i < self.strokes.len() {
            let s = self.strokes.remove(i);
            self.undo.push(Op::Erase(i, s));
            self.redo.clear();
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
            Op::Replace(i, old, _) => {
                if let Some(x) = self.strokes.get_mut(*i) {
                    *x = old.clone();
                }
            }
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
            Op::Replace(i, _, new) => {
                if let Some(x) = self.strokes.get_mut(*i) {
                    *x = new.clone();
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

    fn text(at: (f32, f32), t: &str) -> Stroke {
        Stroke::Text {
            at,
            text: t.into(),
            style: TextStyle {
                family: "Segoe UI",
                size: 20.0,
                color: 0xFF000000,
                bg: 0,
                bold: false,
                italic: false,
                underline: false,
                align: Align::Left,
            },
            ext: (100.0, 30.0),
        }
    }

    #[test]
    fn text_hit_replace_and_erase() {
        let mut ink = Ink::default();
        ink.add(pen(&[(0.0, 0.0), (500.0, 0.0)]));
        ink.add(text((10.0, 10.0), "hello"));
        assert_eq!(ink.text_at((50.0, 20.0), 0.0), Some(1));
        assert_eq!(ink.text_at((50.0, 45.0), 0.0), None);
        assert_eq!(ink.text_at((50.0, 45.0), 6.0), Some(1));
        ink.replace(1, text((10.0, 10.0), "hello world"));
        ink.undo();
        assert_eq!(ink.strokes[1], text((10.0, 10.0), "hello"));
        ink.redo();
        assert_eq!(ink.strokes[1], text((10.0, 10.0), "hello world"));
        // The eraser takes a text box when touching its box.
        assert!(ink.erase_at((60.0, 25.0), 2.0));
        assert_eq!(ink.strokes.len(), 1);
        ink.undo();
        ink.remove(1);
        assert_eq!(ink.strokes.len(), 1);
        ink.undo();
        assert_eq!(ink.strokes.len(), 2);
    }

    #[test]
    fn arrow_head_points_back() {
        let [(p, q), (_, r)] = arrow_head((0.0, 0.0), (100.0, 0.0), 10.0);
        assert_eq!(p, (100.0, 0.0));
        assert!(q.0 < 100.0 && r.0 < 100.0);
        assert!((q.1 + r.1).abs() < 0.001);
    }
}
