//! Keyboard selection, pure so it is unit tested.
//!
//! Follows the original's narrator instructions: arrow keys move the
//! pointer; Enter or Space starts selecting at the pointer; arrow keys then
//! grow the area; Enter takes it. With an existing selection (quick markup,
//! recording) arrows move it and Shift+arrows resize it. Ctrl moves 10 px
//! instead of 1 (our choice; the original's step is not documented).

use gravesnip_core::geometry::{Point, Rect};

pub const VK_LEFT: u16 = 0x25;
pub const VK_UP: u16 = 0x26;
pub const VK_RIGHT: u16 = 0x27;
pub const VK_DOWN: u16 = 0x28;

/// Direction of an arrow key, scaled by the step.
pub fn arrow(vk: u16, ctrl: bool) -> Option<(i32, i32)> {
    let s = if ctrl { 10 } else { 1 };
    match vk {
        VK_LEFT => Some((-s, 0)),
        VK_RIGHT => Some((s, 0)),
        VK_UP => Some((0, -s)),
        VK_DOWN => Some((0, s)),
        _ => None,
    }
}

/// Moves the pointer, kept inside `bounds` (half open).
pub fn move_point(p: Point, d: (i32, i32), bounds: &Rect) -> Point {
    Point::new(
        (p.x + d.0).clamp(bounds.left, bounds.right - 1),
        (p.y + d.1).clamp(bounds.top, bounds.bottom - 1),
    )
}

/// Moves (keeping the size) or resizes (right and bottom edges, at least
/// `min` px) a selection inside `bounds`.
pub fn nudge(sel: &Rect, d: (i32, i32), resize: bool, bounds: &Rect, min: i32) -> Rect {
    if resize {
        let right = (sel.right + d.0).clamp(sel.left + min, bounds.right);
        let bottom = (sel.bottom + d.1).clamp(sel.top + min, bounds.bottom);
        Rect::new(sel.left, sel.top, right, bottom)
    } else {
        sel.offset(d.0, d.1).clamp_move(bounds)
    }
}

/// Next focus index when tabbing through `n` toolbar items.
pub fn tab(cur: Option<usize>, n: usize, back: bool) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match (cur, back) {
        (None, false) => 0,
        (None, true) => n - 1,
        (Some(i), false) => (i + 1) % n,
        (Some(i), true) => (i + n - 1) % n,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_and_steps() {
        assert_eq!(arrow(VK_LEFT, false), Some((-1, 0)));
        assert_eq!(arrow(VK_DOWN, true), Some((0, 10)));
        assert_eq!(arrow(0x41, false), None);
    }

    #[test]
    fn pointer_stays_on_screen() {
        let b = Rect::xywh(0, 0, 100, 100);
        assert_eq!(move_point(Point::new(0, 0), (-1, -1), &b), Point::new(0, 0));
        assert_eq!(
            move_point(Point::new(99, 50), (10, 0), &b),
            Point::new(99, 50)
        );
    }

    #[test]
    fn nudge_moves_and_resizes() {
        let b = Rect::xywh(0, 0, 100, 100);
        let s = Rect::xywh(10, 10, 20, 20);
        assert_eq!(nudge(&s, (5, 0), false, &b, 1), Rect::xywh(15, 10, 20, 20));
        assert_eq!(
            nudge(&s, (100, 0), false, &b, 1),
            Rect::xywh(80, 10, 20, 20)
        );
        assert_eq!(nudge(&s, (5, -3), true, &b, 1), Rect::new(10, 10, 35, 27));
        assert_eq!(nudge(&s, (-50, 0), true, &b, 4), Rect::new(10, 10, 14, 30));
    }

    #[test]
    fn tab_wraps() {
        assert_eq!(tab(None, 3, false), Some(0));
        assert_eq!(tab(Some(2), 3, false), Some(0));
        assert_eq!(tab(Some(0), 3, true), Some(2));
        assert_eq!(tab(None, 0, false), None);
    }
}
