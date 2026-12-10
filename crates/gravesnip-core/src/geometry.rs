//! Rectangles, DPI conversion and freeform shapes in physical pixels.
//!
//! The overlay works in physical pixels of the virtual desktop. Logical
//! (DIP) values only appear in UI layout and in the size readout.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Point { x, y }
    }
}

/// Half open rectangle: `left..right`, `top..bottom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }
    pub const fn xywh(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect::new(x, y, x + w, y + h)
    }
    /// Rectangle spanned by a drag from `a` to `b`, in either direction.
    /// Like the original, the size is the distance moved: a drag from
    /// (x0,y0) to (x1,y1) is |x1-x0| wide, and a click without movement is
    /// empty.
    pub fn from_drag(a: Point, b: Point) -> Self {
        Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
    }
    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }
    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }
    pub fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect::new(
            self.left.max(o.left),
            self.top.max(o.top),
            self.right.min(o.right),
            self.bottom.min(o.bottom),
        );
        if r.right <= r.left || r.bottom <= r.top {
            Rect::default()
        } else {
            r
        }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect::new(
            self.left.min(o.left),
            self.top.min(o.top),
            self.right.max(o.right),
            self.bottom.max(o.bottom),
        )
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(
            self.left + dx,
            self.top + dy,
            self.right + dx,
            self.bottom + dy,
        )
    }
    /// Keeps the rectangle inside `bounds` by moving it, shrinking only if it
    /// is larger than `bounds`. Used when the user drags a whole selection.
    pub fn clamp_move(&self, bounds: &Rect) -> Rect {
        let w = self.width().min(bounds.width());
        let h = self.height().min(bounds.height());
        let x = self.left.clamp(bounds.left, bounds.right - w);
        let y = self.top.clamp(bounds.top, bounds.bottom - h);
        Rect::xywh(x, y, w, h)
    }
}

/// Scale factor helpers. `dpi` is the monitor DPI (96 = 100 percent).
pub fn scale_percent(dpi: u32) -> u32 {
    (dpi * 100 + 48) / 96
}

/// Physical pixels to DIPs, rounded half away from zero like XAML layout.
pub fn to_dip(px: i32, dpi: u32) -> f64 {
    px as f64 * 96.0 / dpi as f64
}

/// DIPs to physical pixels. XAML layout rounding rounds to the nearest pixel.
pub fn to_px(dip: f64, dpi: u32) -> i32 {
    (dip * dpi as f64 / 96.0).round() as i32
}

/// Text of the size popup: physical width and height with a plain "x"
/// between them, as in the original's SelectionAreaToolTip string.
pub fn size_readout(r: &Rect) -> String {
    format!("{} x {}", r.width(), r.height())
}

/// Bounding box of a freeform path.
pub fn bounds_of(points: &[Point]) -> Rect {
    let mut it = points.iter();
    let Some(first) = it.next() else {
        return Rect::default();
    };
    let mut r = Rect::new(first.x, first.y, first.x + 1, first.y + 1);
    for p in it {
        r.left = r.left.min(p.x);
        r.top = r.top.min(p.y);
        r.right = r.right.max(p.x + 1);
        r.bottom = r.bottom.max(p.y + 1);
    }
    r
}

/// Even-odd test against a closed polygon, sampling at the pixel centre.
pub fn polygon_contains(poly: &[Point], x: i32, y: i32) -> bool {
    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (poly[i].x as f64, poly[i].y as f64);
        let (xj, yj) = (poly[j].x as f64, poly[j].y as f64);
        if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Per-row alpha mask for a freeform snip, relative to `bounds_of(poly)`.
/// 255 inside, 0 outside. Row major, width = bounds width.
pub fn freeform_mask(poly: &[Point]) -> (Rect, Vec<u8>) {
    let b = bounds_of(poly);
    let mut m = vec![0u8; (b.width() * b.height()) as usize];
    for y in b.top..b.bottom {
        for x in b.left..b.right {
            if polygon_contains(poly, x, y) {
                m[((y - b.top) * b.width() + (x - b.left)) as usize] = 255;
            }
        }
    }
    (b, m)
}

/// Selection handle hit testing. Returns which edge(s) a point grabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    None,
    Move,
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

pub fn hit_grip(r: &Rect, p: Point, tolerance: i32) -> Grip {
    let near = |a: i32, b: i32| (a - b).abs() <= tolerance;
    let in_x = p.x >= r.left - tolerance && p.x <= r.right + tolerance;
    let in_y = p.y >= r.top - tolerance && p.y <= r.bottom + tolerance;
    if !(in_x && in_y) {
        return Grip::None;
    }
    let (n, s, w, e) = (
        near(p.y, r.top),
        near(p.y, r.bottom),
        near(p.x, r.left),
        near(p.x, r.right),
    );
    match (n, s, w, e) {
        (true, _, true, _) => Grip::NW,
        (true, _, _, true) => Grip::NE,
        (_, true, true, _) => Grip::SW,
        (_, true, _, true) => Grip::SE,
        (true, ..) => Grip::N,
        (_, true, ..) => Grip::S,
        (_, _, true, _) => Grip::W,
        (_, _, _, true) => Grip::E,
        _ if r.contains(p) => Grip::Move,
        _ => Grip::None,
    }
}

/// Applies a grip drag. The opposite edge stays put; edges can cross,
/// in which case the result is normalised.
pub fn apply_grip(r: &Rect, g: Grip, dx: i32, dy: i32) -> Rect {
    let mut n = *r;
    match g {
        Grip::None => {}
        Grip::Move => n = r.offset(dx, dy),
        Grip::N => n.top += dy,
        Grip::S => n.bottom += dy,
        Grip::W => n.left += dx,
        Grip::E => n.right += dx,
        Grip::NE => {
            n.top += dy;
            n.right += dx
        }
        Grip::NW => {
            n.top += dy;
            n.left += dx
        }
        Grip::SE => {
            n.bottom += dy;
            n.right += dx
        }
        Grip::SW => {
            n.bottom += dy;
            n.left += dx
        }
    }
    Rect::new(
        n.left.min(n.right),
        n.top.min(n.bottom),
        n.left.max(n.right),
        n.top.max(n.bottom),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_any_direction() {
        let r = Rect::from_drag(Point::new(10, 20), Point::new(4, 2));
        assert_eq!(r, Rect::new(4, 2, 10, 20));
        assert_eq!((r.width(), r.height()), (6, 18));
        // A 400x300 drag gives a 400x300 snip, in every direction.
        let a = Point::new(100, 100);
        for b in [
            Point::new(500, 400),
            Point::new(-300, 400),
            Point::new(500, -200),
            Point::new(-300, -200),
        ] {
            let r = Rect::from_drag(a, b);
            assert_eq!((r.width(), r.height()), (400, 300));
        }
        assert!(Rect::from_drag(Point::new(5, 5), Point::new(5, 5)).is_empty());
    }

    #[test]
    fn intersect_union() {
        let a = Rect::xywh(0, 0, 100, 100);
        let b = Rect::xywh(50, 50, 100, 100);
        assert_eq!(a.intersect(&b), Rect::new(50, 50, 100, 100));
        assert!(a.intersect(&Rect::xywh(200, 200, 5, 5)).is_empty());
        assert_eq!(a.union(&b), Rect::new(0, 0, 150, 150));
        // Monitors left of the primary have negative coordinates.
        let left = Rect::xywh(-1920, 0, 1920, 1080);
        assert_eq!(left.union(&a), Rect::new(-1920, 0, 100, 1080));
    }

    #[test]
    fn dpi_math() {
        assert_eq!(scale_percent(96), 100);
        assert_eq!(scale_percent(120), 125);
        assert_eq!(scale_percent(144), 150);
        assert_eq!(scale_percent(192), 200);
        assert_eq!(to_px(48.0, 144), 72);
        assert_eq!(to_px(1.0, 120), 1);
        assert_eq!(to_px(13.0, 120), 16);
        assert!((to_dip(150, 144) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn readout() {
        assert_eq!(size_readout(&Rect::xywh(0, 0, 1920, 1080)), "1920 x 1080");
    }

    #[test]
    fn clamp_move_keeps_size() {
        let b = Rect::xywh(0, 0, 100, 100);
        assert_eq!(
            Rect::xywh(90, 95, 20, 20).clamp_move(&b),
            Rect::xywh(80, 80, 20, 20)
        );
        assert_eq!(
            Rect::xywh(-5, -5, 200, 10).clamp_move(&b),
            Rect::xywh(0, 0, 100, 10)
        );
    }

    #[test]
    fn freeform() {
        let tri = [Point::new(0, 0), Point::new(10, 0), Point::new(0, 10)];
        assert_eq!(bounds_of(&tri), Rect::new(0, 0, 11, 11));
        assert!(polygon_contains(&tri, 1, 1));
        assert!(!polygon_contains(&tri, 8, 8));
        let (b, m) = freeform_mask(&tri);
        assert_eq!(m.len(), (b.width() * b.height()) as usize);
        assert_eq!(m[(b.width() + 1) as usize], 255);
        assert_eq!(m[(8 * b.width() + 8) as usize], 0);
        assert!(bounds_of(&[]).is_empty());
    }

    #[test]
    fn grips() {
        let r = Rect::new(100, 100, 200, 200);
        assert_eq!(hit_grip(&r, Point::new(100, 100), 4), Grip::NW);
        assert_eq!(hit_grip(&r, Point::new(203, 150), 4), Grip::E);
        assert_eq!(hit_grip(&r, Point::new(150, 150), 4), Grip::Move);
        assert_eq!(hit_grip(&r, Point::new(10, 10), 4), Grip::None);
        assert_eq!(
            apply_grip(&r, Grip::SE, 10, 20),
            Rect::new(100, 100, 210, 220)
        );
        // Dragging past the opposite edge flips instead of going negative.
        assert_eq!(
            apply_grip(&r, Grip::E, -150, 0),
            Rect::new(50, 100, 100, 200)
        );
    }
}
