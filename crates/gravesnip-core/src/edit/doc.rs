//! The edited screenshot: the original image size, a crop rectangle and an
//! ordered list of annotations (bottom first). Annotations are shared
//! between undo snapshots, so cloning a Doc is cheap.

use super::ink::Stroke;
use super::redact::Category;
use super::shape::{Frame, Shape};
use super::{Pt, RectF, Rgba};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: Align,
    pub color: Rgba,
    /// Background behind the text; transparent for none.
    pub highlight: Rgba,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            font: "Segoe UI".into(),
            size: 24.0,
            bold: false,
            italic: false,
            underline: false,
            align: Align::Left,
            color: Rgba::rgb(0xE81224),
            highlight: Rgba::TRANSPARENT,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextBox {
    /// `a` is the top left; the width is the wrap width and the height is
    /// refreshed from the laid out text.
    pub frame: Frame,
    pub text: String,
    pub style: TextStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Redaction {
    pub rect: RectF,
    /// What quick redact found; None for a manual redaction.
    pub cat: Option<Category>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Stroke(Stroke),
    Shape(Shape),
    Text(TextBox),
    Redaction(Redaction),
}

impl Item {
    pub fn bounds(&self) -> RectF {
        match self {
            Item::Stroke(s) => s.bounds(),
            Item::Shape(s) => s.bounds(),
            Item::Text(t) => t.frame.bounds(),
            Item::Redaction(r) => r.rect,
        }
    }

    /// Shapes and text boxes can be selected, moved and resized.
    pub fn frame(&self) -> Option<&Frame> {
        match self {
            Item::Shape(s) => Some(&s.frame),
            Item::Text(t) => Some(&t.frame),
            _ => None,
        }
    }

    pub fn frame_mut(&mut self) -> Option<&mut Frame> {
        match self {
            Item::Shape(s) => Some(&mut s.frame),
            Item::Text(t) => Some(&mut t.frame),
            _ => None,
        }
    }

    pub fn is_linear(&self) -> bool {
        matches!(self, Item::Shape(s) if s.kind.is_linear())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    /// Size of the original image.
    pub width: u32,
    pub height: u32,
    /// Visible part of the image; annotations outside it are cut off on
    /// export.
    pub crop: RectF,
    pub items: Vec<Arc<Item>>,
}

impl Doc {
    pub fn new(width: u32, height: u32) -> Doc {
        Doc {
            width,
            height,
            crop: RectF::new(0.0, 0.0, width as f32, height as f32),
            items: Vec::new(),
        }
    }

    pub fn full(&self) -> RectF {
        RectF::new(0.0, 0.0, self.width as f32, self.height as f32)
    }

    pub fn push(&mut self, it: Item) -> usize {
        self.items.push(Arc::new(it));
        self.items.len() - 1
    }

    pub fn replace(&mut self, i: usize, it: Item) {
        if let Some(slot) = self.items.get_mut(i) {
            *slot = Arc::new(it);
        }
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
        }
    }

    /// Topmost selectable item (shape or text) under `p`.
    pub fn hit(&self, p: Pt, tol: f32) -> Option<usize> {
        self.items.iter().enumerate().rev().find_map(|(i, it)| {
            let hit = match &**it {
                Item::Shape(s) => s.hit(p, tol),
                Item::Text(t) => t.frame.rect().inflate(tol).contains(t.frame.to_local(p)),
                _ => false,
            };
            hit.then_some(i)
        })
    }

    /// Removes ink strokes under `p`. Returns how many were removed.
    pub fn erase_at(&mut self, p: Pt, radius: f32) -> usize {
        let before = self.items.len();
        self.items
            .retain(|it| !matches!(&**it, Item::Stroke(s) if s.hit(p, radius)));
        before - self.items.len()
    }

    /// "Erase all mark-ups": ink, shapes and text. Redactions stay; they
    /// have their own remove command.
    pub fn erase_all(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(|it| matches!(&**it, Item::Redaction(_)));
        before != self.items.len()
    }

    pub fn has_markup(&self) -> bool {
        self.items
            .iter()
            .any(|it| !matches!(&**it, Item::Redaction(_)))
    }

    pub fn redactions(&self, cat: Option<Category>) -> usize {
        self.items
            .iter()
            .filter(|it| matches!(&***it, Item::Redaction(r) if cat.is_none() || r.cat == cat))
            .count()
    }

    /// Removes redactions of `cat`, or all of them when `cat` is None.
    pub fn remove_redactions(&mut self, cat: Option<Category>) -> usize {
        let before = self.items.len();
        self.items
            .retain(|it| !matches!(&**it, Item::Redaction(r) if cat.is_none() || r.cat == cat));
        before - self.items.len()
    }

    /// Adds redactions for `rects` that are not already redacted.
    pub fn add_redactions(&mut self, rects: &[RectF], cat: Option<Category>) -> usize {
        let mut n = 0;
        for r in rects {
            let exists = self
                .items
                .iter()
                .any(|it| matches!(&**it, Item::Redaction(x) if x.rect == *r));
            if !exists {
                // Redactions go under the markup so ink stays visible.
                let at = self
                    .items
                    .iter()
                    .position(|it| !matches!(&**it, Item::Redaction(_)))
                    .unwrap_or(self.items.len());
                self.items
                    .insert(at, Arc::new(Item::Redaction(Redaction { rect: *r, cat })));
                n += 1;
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::ink::Tip;
    use crate::edit::shape::Kind;

    fn shape(x: f32) -> Item {
        Item::Shape(Shape {
            kind: Kind::Rectangle,
            frame: Frame::new(Pt::new(x, 0.0), Pt::new(x + 10.0, 10.0)),
            outline: Rgba::BLACK,
            fill: Rgba::WHITE,
            width: 2.0,
        })
    }

    #[test]
    fn hit_prefers_topmost() {
        let mut d = Doc::new(100, 100);
        d.push(shape(0.0));
        d.push(shape(5.0));
        assert_eq!(d.hit(Pt::new(7.0, 5.0), 1.0), Some(1));
        assert_eq!(d.hit(Pt::new(2.0, 5.0), 1.0), Some(0));
        assert_eq!(d.hit(Pt::new(50.0, 50.0), 1.0), None);
    }

    #[test]
    fn erasing() {
        let mut d = Doc::new(100, 100);
        let mut s = Stroke::new(Tip::Pen, Rgba::BLACK, 2.0, Pt::new(0.0, 50.0));
        s.add(Pt::new(100.0, 50.0));
        d.push(Item::Stroke(s));
        d.push(shape(0.0));
        d.add_redactions(&[RectF::new(1.0, 1.0, 5.0, 5.0)], Some(Category::Email));
        assert_eq!(d.erase_at(Pt::new(50.0, 80.0), 2.0), 0);
        assert_eq!(d.erase_at(Pt::new(50.0, 51.0), 2.0), 1);
        assert!(d.has_markup());
        assert!(d.erase_all());
        assert!(!d.has_markup());
        assert_eq!(d.redactions(None), 1);
    }

    #[test]
    fn redactions_go_below_markup_and_dedupe() {
        let mut d = Doc::new(100, 100);
        d.push(shape(0.0));
        let r = RectF::new(1.0, 1.0, 5.0, 5.0);
        assert_eq!(d.add_redactions(&[r, r], Some(Category::Phone)), 1);
        assert!(matches!(&*d.items[0], Item::Redaction(_)));
        d.add_redactions(&[RectF::new(9.0, 9.0, 1.0, 1.0)], None);
        assert_eq!(d.redactions(Some(Category::Phone)), 1);
        assert_eq!(d.remove_redactions(Some(Category::Phone)), 1);
        assert_eq!(d.remove_redactions(None), 1);
        assert_eq!(d.items.len(), 1);
    }

    #[test]
    fn clone_shares_items() {
        let mut d = Doc::new(10, 10);
        d.push(shape(0.0));
        let c = d.clone();
        assert!(Arc::ptr_eq(&d.items[0], &c.items[0]));
    }
}
