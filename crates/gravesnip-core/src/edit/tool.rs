//! The editor's interaction state machine: tools, pointer gestures, keys
//! and commands applied to the document, independent of any UI. The window
//! code feeds it pointer positions in view pixels and redraws according to
//! the returned effects.

use super::doc::{Doc, Item, TextBox, TextStyle};
use super::history::History;
use super::ink::{self, Stroke, Tip};
use super::ruler::Ruler;
use super::shape::{self, Frame, Handle, Kind, Shape};
use super::view::{self, CropHandle, View};
use super::{Pt, RectF, Rgba};

pub const UNDO_LIMIT: usize = 100;
/// Hit tolerance in view pixels.
pub const HIT: f32 = 6.0;
/// Eraser radius in view pixels.
pub const ERASER: f32 = 8.0;
/// Ruler snapping distance in view pixels.
pub const SNAP: f32 = 16.0;
pub const EMOJI_SIZE: f32 = 96.0;
pub const TEXT_WIDTH: f32 = 240.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Tool {
    Pen,
    Highlighter,
    Eraser,
    Shape(Kind),
    Text,
    Crop,
    /// Text actions (OCR) mode: no drawing.
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Brushes {
    pub pen: Rgba,
    pub pen_width: f32,
    pub highlighter: Rgba,
    pub highlighter_width: f32,
    pub outline: Rgba,
    pub fill: Rgba,
    pub shape_width: f32,
    pub text: TextStyle,
}

impl Default for Brushes {
    fn default() -> Self {
        Brushes {
            pen: Rgba::rgb(0xE81224),
            pen_width: 4.0,
            highlighter: Rgba::rgb(0xFFFF00),
            highlighter_width: 20.0,
            outline: Rgba::rgb(0xE81224),
            fill: Rgba::TRANSPARENT,
            shape_width: 4.0,
            text: TextStyle::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Delete,
    Escape,
    Enter,
    Left,
    Right,
    Up,
    Down,
}

/// What the UI has to do after an input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fx {
    /// The committed document changed: recompose and refresh undo state.
    pub doc: bool,
    /// Something on screen changed (live ink, adorners, view).
    pub redraw: bool,
    /// An edit finished (pointer up, command): auto-copy point.
    pub committed: bool,
    /// Start editing this text item.
    pub edit_text: Option<usize>,
    /// Show the context menu for the selection.
    pub context: bool,
}

impl Fx {
    fn redraw() -> Fx {
        Fx {
            redraw: true,
            ..Fx::default()
        }
    }
    fn changed() -> Fx {
        Fx {
            doc: true,
            redraw: true,
            committed: true,
            ..Fx::default()
        }
    }
    pub fn or(self, o: Fx) -> Fx {
        Fx {
            doc: self.doc || o.doc,
            redraw: self.redraw || o.redraw,
            committed: self.committed || o.committed,
            edit_text: self.edit_text.or(o.edit_text),
            context: self.context || o.context,
        }
    }
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    Ink(Stroke, bool),
    Erase(Option<Doc>),
    Create(Pt, Shape),
    Edit {
        index: usize,
        handle: Handle,
        start: Frame,
        from: Pt,
        before: Doc,
        moved: bool,
    },
    NewText(Pt, Pt),
    Crop(CropHandle, RectF, Pt),
    Ruler(Pt, Ruler),
    Pan(Pt, Pt),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Arrow,
    Cross,
    Move,
    SizeNS,
    SizeWE,
    SizeNWSE,
    SizeNESW,
    IBeam,
    Hand,
}

pub struct Editor {
    pub doc: Doc,
    pub history: History<Doc>,
    pub view: View,
    pub tool: Tool,
    pub brushes: Brushes,
    pub selection: Option<usize>,
    /// Text item being edited in the text box overlay (hidden on canvas).
    pub editing: Option<usize>,
    /// Pending crop while the crop tool is active.
    pub crop: Option<RectF>,
    pub ruler: Option<Ruler>,
    /// Bumped on every committed document change.
    pub version: u64,
    text_before: Option<Doc>,
    drag: Drag,
    hover: Option<Pt>,
}

impl Editor {
    pub fn new(width: u32, height: u32, vw: f32, vh: f32) -> Editor {
        let doc = Doc::new(width, height);
        let view = View::new(doc.crop, vw, vh);
        Editor {
            doc,
            history: History::new(UNDO_LIMIT),
            view,
            tool: Tool::Pen,
            brushes: Brushes::default(),
            selection: None,
            editing: None,
            crop: None,
            ruler: None,
            version: 0,
            text_before: None,
            drag: Drag::None,
            hover: None,
        }
    }

    fn tol(&self) -> f32 {
        HIT / self.view.zoom
    }

    /// Applies `f` to the document as one undoable edit when it returns
    /// true.
    pub fn change(&mut self, f: impl FnOnce(&mut Doc) -> bool) -> Fx {
        let before = self.doc.clone();
        if f(&mut self.doc) {
            self.history.push(before);
            self.after_change();
            Fx::changed()
        } else {
            self.doc = before;
            Fx::default()
        }
    }

    fn after_change(&mut self) {
        self.version += 1;
        if self.selection.is_some_and(|i| i >= self.doc.items.len()) {
            self.selection = None;
        }
    }

    fn crop_changed(&mut self, old: RectF) {
        if self.doc.crop != old && self.crop.is_none() {
            self.view = View::new(self.doc.crop, self.view.vw, self.view.vh);
        }
    }

    pub fn undo(&mut self) -> Fx {
        self.finish_text();
        let old = self.doc.crop;
        match self.history.undo(self.doc.clone()) {
            Ok(d) => {
                self.doc = d;
                self.selection = None;
                self.after_change();
                self.crop_changed(old);
                Fx::changed()
            }
            Err(_) => Fx::default(),
        }
    }

    pub fn redo(&mut self) -> Fx {
        self.finish_text();
        let old = self.doc.crop;
        match self.history.redo(self.doc.clone()) {
            Ok(d) => {
                self.doc = d;
                self.selection = None;
                self.after_change();
                self.crop_changed(old);
                Fx::changed()
            }
            Err(_) => Fx::default(),
        }
    }

    pub fn set_tool(&mut self, t: Tool) -> Fx {
        let mut fx = self.finish_text();
        if self.tool == Tool::Crop && t != Tool::Crop {
            fx = fx.or(self.cancel_crop());
        }
        let keep = matches!((&self.tool, &t), (Tool::Shape(_), Tool::Shape(_)));
        if !keep {
            self.selection = None;
        }
        if t == Tool::Crop {
            self.crop = Some(self.doc.crop);
            self.view = View::new(self.doc.full(), self.view.vw, self.view.vh);
        }
        self.tool = t;
        self.drag = Drag::None;
        fx.or(Fx::redraw())
    }

    pub fn apply_crop(&mut self) -> Fx {
        let Some(c) = self.crop.take() else {
            return Fx::default();
        };
        let c = RectF::new(c.x.round(), c.y.round(), c.w.round(), c.h.round());
        let fx = self.change(|d| {
            let ch = d.crop != c;
            d.crop = c;
            ch
        });
        self.view = View::new(self.doc.crop, self.view.vw, self.view.vh);
        self.tool = Tool::None;
        fx.or(Fx::redraw())
    }

    pub fn cancel_crop(&mut self) -> Fx {
        if self.crop.take().is_none() {
            return Fx::default();
        }
        self.view = View::new(self.doc.crop, self.view.vw, self.view.vh);
        self.tool = Tool::None;
        Fx::redraw()
    }

    /// The item being drawn, shown over the composed document.
    pub fn live(&self) -> Option<Item> {
        match &self.drag {
            Drag::Ink(s, _) => Some(Item::Stroke(s.clone())),
            Drag::Create(_, s) => Some(Item::Shape(s.clone())),
            Drag::Edit { index, .. } => self.doc.items.get(*index).map(|i| (**i).clone()),
            _ => None,
        }
    }

    /// Item left out of the composed layer: the one being edited or moved.
    pub fn skip(&self) -> Option<usize> {
        match &self.drag {
            Drag::Edit { index, .. } => Some(*index),
            _ => self.editing,
        }
    }

    /// Whether composing must happen per move (never for the drags above).
    pub fn dragging(&self) -> bool {
        !matches!(self.drag, Drag::None)
    }

    /// Selection adorner: frame and whether it is a line.
    pub fn adorner(&self) -> Option<(Frame, bool)> {
        if matches!(self.drag, Drag::Create(..)) {
            return None;
        }
        let it = self.doc.items.get(self.selection?)?;
        Some((*it.frame()?, it.is_linear()))
    }

    pub fn eraser(&self) -> Option<(Pt, f32)> {
        (self.tool == Tool::Eraser)
            .then_some(self.hover)
            .flatten()
            .map(|p| (p, ERASER / self.view.zoom))
    }

    pub fn pointer_down(&mut self, vp: Pt, _m: Mods, b: Button) -> Fx {
        let p = self.view.to_image(vp);
        self.hover = Some(p);
        if b == Button::Middle {
            self.drag = Drag::Pan(vp, self.view.scroll);
            return Fx::default();
        }
        let mut fx = Fx::default();
        if self.editing.is_some() {
            let inside = self
                .editing
                .and_then(|i| self.doc.items.get(i))
                .is_some_and(|it| it.bounds().contains(p));
            if inside {
                return fx;
            }
            fx = self.finish_text();
        }
        if b == Button::Right {
            if matches!(self.tool, Tool::Shape(_) | Tool::Text) {
                if let Some(i) = self.doc.hit(p, self.tol()) {
                    self.selection = Some(i);
                    return fx.or(Fx {
                        redraw: true,
                        context: true,
                        ..Fx::default()
                    });
                }
            }
            return fx.or(Fx {
                context: true,
                ..Fx::default()
            });
        }
        if let Some(r) = self.ruler {
            let on_edge = matches!(self.tool, Tool::Pen | Tool::Highlighter)
                && r.snap(p, SNAP / self.view.zoom).is_some();
            if r.contains(p) && !on_edge {
                self.drag = Drag::Ruler(p, r);
                return fx;
            }
        }
        let zoom = self.view.zoom;
        match self.tool.clone() {
            Tool::Pen | Tool::Highlighter => {
                let (tip, c, w) = if self.tool == Tool::Pen {
                    (Tip::Pen, self.brushes.pen, self.brushes.pen_width)
                } else {
                    (
                        Tip::Highlighter,
                        self.brushes.highlighter,
                        self.brushes.highlighter_width,
                    )
                };
                let snapped = self.ruler.and_then(|r| r.snap(p, SNAP / zoom));
                let start = snapped.unwrap_or(p);
                self.drag = Drag::Ink(
                    Stroke::new(tip, c, ink::clamp_width(tip, w), start),
                    snapped.is_some(),
                );
                fx.or(Fx::redraw())
            }
            Tool::Eraser => {
                let before = self.doc.clone();
                let n = self.doc.erase_at(p, ERASER / zoom);
                self.drag = Drag::Erase((n > 0).then_some(before));
                if n > 0 {
                    self.version += 1;
                    return fx.or(Fx {
                        doc: true,
                        redraw: true,
                        ..Fx::default()
                    });
                }
                fx.or(Fx::redraw())
            }
            Tool::Shape(kind) => {
                if let Some((f, lin)) = self.adorner() {
                    if let Some(h) = shape::hit_handle(&f, lin, p, zoom) {
                        return fx.or(self.begin_edit(self.selection.unwrap(), h, f, p));
                    }
                    // Inside the selected box moves it, even if unfilled.
                    if !lin && f.rect().contains(f.to_local(p)) {
                        return fx.or(self.begin_edit(self.selection.unwrap(), Handle::Body, f, p));
                    }
                }
                if let Some(i) = self.doc.hit(p, self.tol()) {
                    if matches!(&*self.doc.items[i], Item::Shape(_)) {
                        self.selection = Some(i);
                        let f = *self.doc.items[i].frame().unwrap();
                        return fx.or(self.begin_edit(i, Handle::Body, f, p));
                    }
                }
                self.selection = None;
                let s = Shape {
                    kind: if matches!(kind, Kind::Emoji(_)) {
                        Kind::Rectangle
                    } else {
                        kind
                    },
                    frame: Frame::new(p, p),
                    outline: self.brushes.outline,
                    fill: self.brushes.fill,
                    width: self.brushes.shape_width,
                };
                self.drag = Drag::Create(p, s);
                fx.or(Fx::redraw())
            }
            Tool::Text => {
                if let Some((f, lin)) = self.adorner() {
                    if let Some(h) = shape::hit_handle(&f, lin, p, zoom) {
                        return fx.or(self.begin_edit(self.selection.unwrap(), h, f, p));
                    }
                    // Inside the selected box moves it, even if unfilled.
                    if !lin && f.rect().contains(f.to_local(p)) {
                        return fx.or(self.begin_edit(self.selection.unwrap(), Handle::Body, f, p));
                    }
                }
                if let Some(i) = self.doc.hit(p, self.tol()) {
                    if matches!(&*self.doc.items[i], Item::Text(_)) {
                        self.selection = Some(i);
                        let f = *self.doc.items[i].frame().unwrap();
                        return fx.or(self.begin_edit(i, Handle::Body, f, p));
                    }
                }
                self.selection = None;
                self.drag = Drag::NewText(p, p);
                fx.or(Fx::redraw())
            }
            Tool::Crop => {
                if let Some(c) = self.crop {
                    if let Some(h) = view::hit_crop(c, p, 12.0 / zoom) {
                        self.drag = Drag::Crop(h, c, p);
                    }
                }
                fx
            }
            Tool::None => {
                if self.view.can_scroll() != (false, false) {
                    self.drag = Drag::Pan(vp, self.view.scroll);
                }
                fx
            }
        }
    }

    fn begin_edit(&mut self, index: usize, handle: Handle, start: Frame, from: Pt) -> Fx {
        self.drag = Drag::Edit {
            index,
            handle,
            start,
            from,
            before: self.doc.clone(),
            moved: false,
        };
        self.version += 1;
        Fx {
            doc: true,
            redraw: true,
            ..Fx::default()
        }
    }

    pub fn pointer_move(&mut self, vp: Pt, m: Mods) -> Fx {
        let p = self.view.to_image(vp);
        self.hover = Some(p);
        let zoom = self.view.zoom;
        let ruler = self.ruler;
        let tol = self.tol();
        match &mut self.drag {
            Drag::None => {
                if self.tool == Tool::Eraser {
                    Fx::redraw()
                } else {
                    Fx::default()
                }
            }
            Drag::Ink(s, on_ruler) => {
                let q = match (ruler, *on_ruler) {
                    (Some(r), true) => r.project(p),
                    _ => p,
                };
                if s.add(q) {
                    Fx::redraw()
                } else {
                    Fx::default()
                }
            }
            Drag::Erase(before) => {
                let snapshot = self.doc.clone();
                let n = self.doc.erase_at(p, ERASER / zoom);
                if n > 0 {
                    if before.is_none() {
                        *before = Some(snapshot);
                    }
                    self.version += 1;
                    return Fx {
                        doc: true,
                        redraw: true,
                        ..Fx::default()
                    };
                }
                Fx::redraw()
            }
            Drag::Create(start, s) => {
                let mut b = p;
                if m.shift {
                    if s.kind.is_linear() {
                        b = shape::snap_angle(*start, p, 15.0);
                    } else {
                        let d = p.sub(*start);
                        let side = d.x.abs().max(d.y.abs());
                        b = Pt::new(start.x + side * d.x.signum(), start.y + side * d.y.signum());
                    }
                }
                s.frame = Frame::new(*start, b);
                Fx::redraw()
            }
            Drag::Edit {
                index,
                handle,
                start,
                from,
                moved,
                ..
            } => {
                if !*moved && p.dist(*from) < tol / 2.0 {
                    return Fx::default();
                }
                *moved = true;
                let f = shape::drag(start, *handle, *from, p, m.shift);
                let i = *index;
                if let Some(it) = self.doc.items.get(i) {
                    let mut it = (**it).clone();
                    if let Some(fr) = it.frame_mut() {
                        *fr = f;
                    }
                    self.doc.replace(i, it);
                }
                Fx::redraw()
            }
            Drag::NewText(_, cur) => {
                *cur = p;
                Fx::redraw()
            }
            Drag::Crop(h, start, from) => {
                let r = view::drag_crop(*start, *h, p.sub(*from), self.doc.full());
                self.crop = Some(r);
                Fx::redraw()
            }
            Drag::Ruler(from, start) => {
                let mut r = *start;
                r.center = start.center.add(p.sub(*from));
                self.ruler = Some(r);
                Fx::redraw()
            }
            Drag::Pan(from, scroll) => {
                let d = vp.sub(*from);
                self.view.scroll = *scroll;
                self.view.scroll_by(-d.x, -d.y);
                Fx::redraw()
            }
        }
    }

    pub fn pointer_up(&mut self, vp: Pt, m: Mods) -> Fx {
        let fx = self.pointer_move(vp, m);
        let zoom = self.view.zoom;
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        match drag {
            Drag::Ink(s, _) => fx.or(self.change(|d| {
                d.push(Item::Stroke(s));
                true
            })),
            Drag::Erase(Some(before)) => {
                self.history.push(before);
                self.after_change();
                fx.or(Fx::changed())
            }
            Drag::Create(_, s) => {
                let r = s.frame.rect();
                let small = if s.kind.is_linear() {
                    s.frame.a.dist(s.frame.b) < 3.0 / zoom
                } else {
                    r.w < 3.0 / zoom && r.h < 3.0 / zoom
                };
                if small {
                    return fx.or(Fx::redraw());
                }
                let mut i = 0;
                let out = fx.or(self.change(|d| {
                    i = d.push(Item::Shape(s));
                    true
                }));
                self.selection = Some(i);
                out
            }
            Drag::Edit {
                index,
                before,
                moved,
                ..
            } => {
                if moved {
                    self.history.push(before);
                    self.after_change();
                    return fx.or(Fx::changed());
                }
                self.version += 1;
                let mut out = fx.or(Fx {
                    doc: true,
                    redraw: true,
                    ..Fx::default()
                });
                if self.tool == Tool::Text {
                    self.editing = Some(index);
                    self.text_before = Some(before);
                    out.edit_text = Some(index);
                }
                out
            }
            Drag::NewText(a, b) => {
                let w = (b.x - a.x).abs();
                let w = if w * zoom < 16.0 {
                    TEXT_WIDTH / zoom.min(1.0)
                } else {
                    w
                };
                let x = a.x.min(b.x);
                let h = self.brushes.text.size * 1.4;
                let tb = TextBox {
                    frame: Frame::new(Pt::new(x, a.y.min(b.y)), Pt::new(x + w, a.y.min(b.y) + h)),
                    text: String::new(),
                    style: self.brushes.text.clone(),
                };
                // Added without an undo step; it becomes one when text is
                // committed (empty boxes are dropped).
                self.text_before = Some(self.doc.clone());
                let i = self.doc.push(Item::Text(tb));
                self.version += 1;
                self.selection = Some(i);
                self.editing = Some(i);
                fx.or(Fx {
                    doc: true,
                    redraw: true,
                    edit_text: Some(i),
                    ..Fx::default()
                })
            }
            Drag::Crop(..) | Drag::Ruler(..) | Drag::Pan(..) => fx.or(Fx::redraw()),
            Drag::None | Drag::Erase(None) => fx,
        }
    }

    /// Pointer moving with no button down: only the eraser outline follows.
    pub fn hover(&mut self, vp: Pt) -> Fx {
        self.hover = Some(self.view.to_image(vp));
        if self.tool == Tool::Eraser {
            Fx::redraw()
        } else {
            Fx::default()
        }
    }

    /// The pointer was taken away mid-gesture: undo what the gesture did.
    pub fn pointer_cancel(&mut self) -> Fx {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Erase(Some(before)) | Drag::Edit { before, .. } => {
                self.doc = before;
                self.version += 1;
                Fx {
                    doc: true,
                    redraw: true,
                    ..Fx::default()
                }
            }
            _ => Fx::redraw(),
        }
    }

    pub fn pointer_exit(&mut self) -> Fx {
        self.hover = None;
        Fx::redraw()
    }

    /// Updates the text box being edited (text and style) without an undo
    /// step; `height` is the laid out height.
    pub fn update_text(&mut self, text: &str, style: &TextStyle, height: f32) {
        let Some(i) = self.editing else { return };
        if let Some(Item::Text(t)) = self.doc.items.get(i).map(|x| (**x).clone()) {
            let mut t = t;
            t.text = text.to_string();
            t.style = style.clone();
            t.frame.b.y = t.frame.a.y + height.max(style.size * 1.2);
            self.doc.replace(i, Item::Text(t));
        }
    }

    /// Ends text editing: an empty box is removed, otherwise the edit
    /// becomes one undo step.
    pub fn finish_text(&mut self) -> Fx {
        let Some(i) = self.editing.take() else {
            return Fx::default();
        };
        let before = self.text_before.take();
        if matches!(self.doc.items.get(i).map(|x| &**x), Some(Item::Text(t)) if t.text.trim().is_empty())
        {
            self.doc.remove(i);
            self.selection = None;
        }
        self.version += 1;
        match before {
            Some(b) if b != self.doc => {
                self.history.push(b);
                self.after_change();
                Fx::changed()
            }
            _ => {
                self.after_change();
                Fx {
                    doc: true,
                    redraw: true,
                    ..Fx::default()
                }
            }
        }
    }

    pub fn key(&mut self, k: Key, m: Mods) -> Fx {
        match k {
            Key::Escape => {
                if self.tool == Tool::Crop {
                    return self.cancel_crop();
                }
                if self.editing.is_some() {
                    return self.finish_text();
                }
                if self.selection.take().is_some() {
                    return Fx::redraw();
                }
                Fx::default()
            }
            Key::Enter => {
                if self.tool == Tool::Crop {
                    return self.apply_crop();
                }
                Fx::default()
            }
            Key::Delete => self.delete_selection(),
            Key::Left | Key::Right | Key::Up | Key::Down => {
                let Some(i) = self.selection else {
                    return Fx::default();
                };
                let s = if m.shift { 10.0 } else { 1.0 } / self.view.zoom.max(1.0);
                let d = match k {
                    Key::Left => Pt::new(-s, 0.0),
                    Key::Right => Pt::new(s, 0.0),
                    Key::Up => Pt::new(0.0, -s),
                    _ => Pt::new(0.0, s),
                };
                self.change(|doc| {
                    let mut it = (*doc.items[i]).clone();
                    if let Some(f) = it.frame_mut() {
                        f.translate(d);
                    }
                    doc.replace(i, it);
                    true
                })
            }
        }
    }

    pub fn delete_selection(&mut self) -> Fx {
        let Some(i) = self.selection.take() else {
            return Fx::default();
        };
        self.change(|d| {
            d.remove(i);
            true
        })
    }

    /// Rotates the selected item by `deg` clockwise.
    pub fn rotate_selection(&mut self, deg: f32) -> Fx {
        let Some(i) = self.selection else {
            return Fx::default();
        };
        self.change(|d| {
            let mut it = (*d.items[i]).clone();
            let linear = it.is_linear();
            let Some(f) = it.frame_mut() else {
                return false;
            };
            if linear {
                let c = f.center();
                f.a = f.a.rotate_around(c, deg);
                f.b = f.b.rotate_around(c, deg);
            } else {
                f.rot = (f.rot + deg).rem_euclid(360.0);
            }
            d.replace(i, it);
            true
        })
    }

    /// Changes colours or width of the selected shape, as the shapes
    /// toolbar does when something is selected.
    pub fn restyle_selection(&mut self) -> Fx {
        let Some(i) = self.selection else {
            return Fx::default();
        };
        let b = self.brushes.clone();
        self.change(|d| match &*d.items[i] {
            Item::Shape(s) if !matches!(s.kind, Kind::Emoji(_)) => {
                let mut s = s.clone();
                let changed =
                    s.outline != b.outline || s.fill != b.fill || s.width != b.shape_width;
                s.outline = b.outline;
                s.fill = b.fill;
                s.width = b.shape_width;
                d.replace(i, Item::Shape(s));
                changed
            }
            _ => false,
        })
    }

    pub fn insert_emoji(&mut self, e: &str) -> Fx {
        self.finish_text();
        let c = self
            .view
            .to_image(Pt::new(self.view.vw / 2.0, self.view.vh / 2.0));
        let h = EMOJI_SIZE / self.view.zoom / 2.0;
        let s = Shape {
            kind: Kind::Emoji(e.to_string()),
            frame: Frame::new(Pt::new(c.x - h, c.y - h), Pt::new(c.x + h, c.y + h)),
            outline: Rgba::BLACK,
            fill: Rgba::TRANSPARENT,
            width: 1.0,
        };
        if !matches!(self.tool, Tool::Shape(_)) {
            self.tool = Tool::Shape(Kind::Rectangle);
        }
        let mut i = 0;
        let fx = self.change(|d| {
            i = d.push(Item::Shape(s));
            true
        });
        self.selection = Some(i);
        fx
    }

    pub fn erase_all(&mut self) -> Fx {
        self.editing = None;
        self.selection = None;
        self.change(|d| d.erase_all())
    }

    /// Ctrl+wheel zooms at the pointer, wheel over the ruler turns it,
    /// otherwise the wheel scrolls (Shift: sideways).
    pub fn wheel(&mut self, vp: Pt, delta: f32, m: Mods, horizontal: bool) -> Fx {
        let p = self.view.to_image(vp);
        if m.ctrl {
            let z = if delta > 0.0 {
                self.view.step_in()
            } else {
                self.view.step_out()
            };
            self.view.zoom_at(z, vp);
            return Fx::redraw();
        }
        if let Some(r) = self.ruler.as_mut() {
            if r.contains(p) {
                r.angle = (r.angle + delta.signum() * 1.0).rem_euclid(360.0);
                return Fx::redraw();
            }
        }
        let amount = -delta;
        if horizontal || m.shift {
            self.view.scroll_by(amount, 0.0);
        } else {
            self.view.scroll_by(0.0, amount);
        }
        Fx::redraw()
    }

    pub fn toggle_ruler(&mut self, protractor: bool) -> Fx {
        match self.ruler {
            Some(r) if r.protractor == protractor => self.ruler = None,
            _ => {
                let c = self
                    .view
                    .to_image(Pt::new(self.view.vw / 2.0, self.view.vh / 2.0));
                self.ruler = Some(Ruler::new(c, protractor));
            }
        }
        Fx::redraw()
    }

    pub fn cursor(&self, vp: Pt) -> Cursor {
        let p = self.view.to_image(vp);
        let zoom = self.view.zoom;
        if self.ruler.is_some_and(|r| r.contains(p)) {
            return Cursor::Move;
        }
        let size = |h: Handle, rot: f32| {
            let base = match h {
                Handle::N | Handle::S => 90.0,
                Handle::E | Handle::W => 0.0,
                Handle::NW | Handle::SE => 45.0,
                Handle::NE | Handle::SW => 135.0,
                _ => return Cursor::Move,
            };
            match (((base + rot) / 45.0).round() as i32).rem_euclid(4) {
                0 => Cursor::SizeWE,
                1 => Cursor::SizeNWSE,
                2 => Cursor::SizeNS,
                _ => Cursor::SizeNESW,
            }
        };
        match &self.tool {
            Tool::Pen | Tool::Highlighter | Tool::Eraser => Cursor::Cross,
            Tool::Crop => match self.crop.and_then(|c| view::hit_crop(c, p, 12.0 / zoom)) {
                Some(CropHandle::N | CropHandle::S) => Cursor::SizeNS,
                Some(CropHandle::E | CropHandle::W) => Cursor::SizeWE,
                Some(CropHandle::NW | CropHandle::SE) => Cursor::SizeNWSE,
                Some(CropHandle::NE | CropHandle::SW) => Cursor::SizeNESW,
                Some(CropHandle::Move) => Cursor::Move,
                None => Cursor::Arrow,
            },
            Tool::Shape(_) | Tool::Text => {
                if let Some((f, lin)) = self.adorner() {
                    if let Some(h) = shape::hit_handle(&f, lin, p, zoom) {
                        return match h {
                            Handle::Rotate => Cursor::Hand,
                            Handle::Start | Handle::End => Cursor::Cross,
                            h => size(h, f.rot),
                        };
                    }
                }
                if self.doc.hit(p, self.tol()).is_some() {
                    return Cursor::Move;
                }
                if self.tool == Tool::Text {
                    Cursor::IBeam
                } else {
                    Cursor::Cross
                }
            }
            Tool::None => Cursor::Arrow,
        }
    }

    pub fn resize(&mut self, vw: f32, vh: f32) -> Fx {
        let fit_before = (self.view.zoom - self.view.initial_zoom()).abs() < 1e-4;
        self.view.resize(vw, vh);
        if fit_before {
            self.view.zoom = self.view.initial_zoom();
            self.view.clamp();
        }
        Fx::redraw()
    }

    pub fn zoom_to(&mut self, z: f32) -> Fx {
        self.view.zoom_center(z);
        Fx::redraw()
    }

    pub fn zoom_fit(&mut self) -> Fx {
        let z = self.view.fit_zoom();
        self.view.zoom_center(z);
        Fx::redraw()
    }
}

/// One line of an editor test script (GRAVESNIP_EDITOR_SCRIPT): drives the
/// controller without a mouse. Coordinates are image pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Tool(Tool),
    Down(Pt),
    Move(Pt),
    Up(Pt),
    Drag(Vec<Pt>),
    Key(Key),
    Text(String),
    Command(String),
    Export(String),
    Capture(String),
    Color(Rgba),
    Width(f32),
    Shift(bool),
    /// Milliseconds to let the UI run before the next op.
    Wait(u64),
}

pub fn parse_script(src: &str) -> Vec<Op> {
    let mut out = Vec::new();
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let nums: Vec<f32> = rest
            .split([' ', ','])
            .filter_map(|s| s.parse().ok())
            .collect();
        let pts: Vec<Pt> = nums
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| Pt::new(c[0], c[1]))
            .collect();
        let op = match cmd {
            "tool" => Some(Op::Tool(match rest {
                "pen" => Tool::Pen,
                "highlighter" => Tool::Highlighter,
                "eraser" => Tool::Eraser,
                "rectangle" => Tool::Shape(Kind::Rectangle),
                "oval" => Tool::Shape(Kind::Oval),
                "line" => Tool::Shape(Kind::Line),
                "arrow" => Tool::Shape(Kind::Arrow),
                "text" => Tool::Text,
                "crop" => Tool::Crop,
                _ => Tool::None,
            })),
            "down" => pts.first().map(|p| Op::Down(*p)),
            "move" => pts.first().map(|p| Op::Move(*p)),
            "up" => pts.first().map(|p| Op::Up(*p)),
            "drag" if pts.len() >= 2 => Some(Op::Drag(pts)),
            "key" => match rest {
                "delete" => Some(Key::Delete),
                "escape" => Some(Key::Escape),
                "enter" => Some(Key::Enter),
                _ => None,
            }
            .map(Op::Key),
            "type" => Some(Op::Text(rest.to_string())),
            "cmd" => Some(Op::Command(rest.to_string())),
            "export" => Some(Op::Export(rest.to_string())),
            "capture" => Some(Op::Capture(rest.to_string())),
            "color" => Rgba::parse(rest).map(Op::Color),
            "width" => nums.first().map(|w| Op::Width(*w)),
            "shift" => Some(Op::Shift(rest == "on")),
            "wait" => rest.parse().ok().map(Op::Wait),
            _ => None,
        };
        out.extend(op);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed() -> Editor {
        // 800x500 image in a large viewport: zoom 1, image centred.
        let mut e = Editor::new(800, 500, 848.0, 548.0);
        assert_eq!(e.view.zoom, 1.0);
        e.set_tool(Tool::Pen);
        e
    }

    /// Image point to view point.
    fn v(e: &Editor, x: f32, y: f32) -> Pt {
        e.view.to_view(Pt::new(x, y))
    }

    fn stroke(e: &mut Editor, pts: &[(f32, f32)]) -> Fx {
        let m = Mods::default();
        let mut fx = e.pointer_down(v(e, pts[0].0, pts[0].1), m, Button::Left);
        for p in &pts[1..] {
            fx = fx.or(e.pointer_move(v(e, p.0, p.1), m));
        }
        let l = pts[pts.len() - 1];
        fx.or(e.pointer_up(v(e, l.0, l.1), m))
    }

    #[test]
    fn cursors_per_tool() {
        let mut e = ed();
        let p = v(&e, 400.0, 250.0);
        assert_eq!(e.cursor(p), Cursor::Cross);
        e.set_tool(Tool::Text);
        assert_eq!(e.cursor(p), Cursor::IBeam);
        e.set_tool(Tool::None);
        assert_eq!(e.cursor(p), Cursor::Arrow);
        // A new rectangle: over it Move, on its corner a diagonal resize.
        e.set_tool(Tool::Shape(Kind::Rectangle));
        let m = Mods::default();
        e.pointer_down(v(&e, 100.0, 100.0), m, Button::Left);
        e.pointer_move(v(&e, 200.0, 180.0), m);
        e.pointer_up(v(&e, 200.0, 180.0), m);
        assert_eq!(e.cursor(v(&e, 100.0, 140.0)), Cursor::SizeWE);
        assert_eq!(e.cursor(v(&e, 200.0, 180.0)), Cursor::SizeNWSE);
        assert_eq!(e.cursor(v(&e, 600.0, 400.0)), Cursor::Cross);
        e.set_tool(Tool::Crop);
        assert_eq!(e.cursor(v(&e, 0.0, 0.0)), Cursor::SizeNWSE);
        assert_eq!(e.cursor(v(&e, 400.0, 250.0)), Cursor::Move);
    }

    #[test]
    fn pen_stroke_undo_redo() {
        let mut e = ed();
        let fx = stroke(&mut e, &[(10.0, 10.0), (50.0, 50.0), (90.0, 20.0)]);
        assert!(fx.doc && fx.committed);
        assert_eq!(e.doc.items.len(), 1);
        assert!(e.history.can_undo());
        e.undo();
        assert!(e.doc.items.is_empty());
        e.redo();
        assert_eq!(e.doc.items.len(), 1);
        assert!(e.history.dirty());
    }

    #[test]
    fn live_stroke_is_not_committed_until_up() {
        let mut e = ed();
        let m = Mods::default();
        e.pointer_down(v(&e, 10.0, 10.0), m, Button::Left);
        e.pointer_move(v(&e, 40.0, 10.0), m);
        assert!(e.live().is_some());
        assert!(e.doc.items.is_empty());
        e.pointer_up(v(&e, 60.0, 10.0), m);
        assert!(e.live().is_none());
        assert_eq!(e.doc.items.len(), 1);
    }

    #[test]
    fn eraser_removes_strokes_in_one_undo_step() {
        let mut e = ed();
        stroke(&mut e, &[(10.0, 100.0), (200.0, 100.0)]);
        stroke(&mut e, &[(10.0, 200.0), (200.0, 200.0)]);
        e.set_tool(Tool::Eraser);
        stroke(
            &mut e,
            &[
                (100.0, 50.0),
                (100.0, 100.0),
                (100.0, 150.0),
                (100.0, 200.0),
            ],
        );
        assert!(e.doc.items.is_empty());
        e.undo();
        assert_eq!(e.doc.items.len(), 2);
    }

    #[test]
    fn shape_create_select_move_resize_delete() {
        let mut e = ed();
        e.set_tool(Tool::Shape(Kind::Rectangle));
        stroke(&mut e, &[(100.0, 100.0), (150.0, 140.0), (200.0, 180.0)]);
        assert_eq!(e.doc.items.len(), 1);
        assert_eq!(e.selection, Some(0));
        let (f, _) = e.adorner().unwrap();
        assert_eq!(f.rect(), RectF::new(100.0, 100.0, 100.0, 80.0));
        // Move by its body.
        stroke(&mut e, &[(150.0, 140.0), (160.0, 150.0), (170.0, 160.0)]);
        assert_eq!(
            e.adorner().unwrap().0.rect(),
            RectF::new(120.0, 120.0, 100.0, 80.0)
        );
        // Resize by the SE handle.
        stroke(&mut e, &[(220.0, 200.0), (240.0, 210.0), (260.0, 220.0)]);
        assert_eq!(
            e.adorner().unwrap().0.rect(),
            RectF::new(120.0, 120.0, 140.0, 100.0)
        );
        assert!(e.history.dirty());
        e.key(Key::Delete, Mods::default());
        assert!(e.doc.items.is_empty());
        e.undo();
        assert_eq!(e.doc.items.len(), 1);
    }

    #[test]
    fn rotate_handle_and_menu() {
        let mut e = ed();
        e.set_tool(Tool::Shape(Kind::Oval));
        stroke(&mut e, &[(100.0, 100.0), (200.0, 200.0)]);
        e.rotate_selection(90.0);
        assert_eq!(e.adorner().unwrap().0.rot, 90.0);
        e.rotate_selection(-90.0);
        assert_eq!(e.adorner().unwrap().0.rot, 0.0);
        // Drag the rotate handle (28 px above the top centre) to the right
        // side of the centre: +90 degrees.
        stroke(&mut e, &[(150.0, 72.0), (200.0, 100.0), (250.0, 150.0)]);
        assert!((e.adorner().unwrap().0.rot - 90.0).abs() < 1.0);
    }

    #[test]
    fn click_without_drag_makes_no_shape() {
        let mut e = ed();
        e.set_tool(Tool::Shape(Kind::Line));
        stroke(&mut e, &[(100.0, 100.0), (100.5, 100.0)]);
        assert!(e.doc.items.is_empty());
    }

    #[test]
    fn shift_makes_squares() {
        let mut e = ed();
        e.set_tool(Tool::Shape(Kind::Rectangle));
        let m = Mods {
            shift: true,
            ctrl: false,
        };
        e.pointer_down(v(&e, 10.0, 10.0), m, Button::Left);
        e.pointer_up(v(&e, 110.0, 60.0), m);
        let r = e.adorner().unwrap().0.rect();
        assert_eq!((r.w, r.h), (100.0, 100.0));
    }

    #[test]
    fn text_box_lifecycle() {
        let mut e = ed();
        e.set_tool(Tool::Text);
        let fx = stroke(&mut e, &[(100.0, 100.0)]);
        let i = fx.edit_text.unwrap();
        assert_eq!(e.skip(), Some(i));
        let st = e.brushes.text.clone();
        e.update_text("Hello", &st, 30.0);
        let fx = e.finish_text();
        assert!(fx.committed);
        assert_eq!(e.doc.items.len(), 1);
        e.undo();
        assert!(e.doc.items.is_empty());
        e.redo();
        // Edit again: click on it, type, finish; undo restores old text.
        let fx = stroke(&mut e, &[(110.0, 110.0)]);
        assert_eq!(fx.edit_text, Some(0));
        e.update_text("Hello world", &st, 30.0);
        e.finish_text();
        assert!(matches!(&*e.doc.items[0], Item::Text(t) if t.text == "Hello world"));
        e.undo();
        assert!(matches!(&*e.doc.items[0], Item::Text(t) if t.text == "Hello"));
        // An empty new box disappears without an undo step.
        e.set_tool(Tool::Text);
        let n = e.doc.items.len();
        stroke(&mut e, &[(300.0, 300.0)]);
        e.finish_text();
        assert_eq!(e.doc.items.len(), n);
    }

    #[test]
    fn crop_apply_cancel_undo() {
        let mut e = ed();
        e.set_tool(Tool::Crop);
        assert_eq!(e.crop, Some(RectF::new(0.0, 0.0, 800.0, 500.0)));
        // Drag the NW corner in.
        stroke(&mut e, &[(0.0, 0.0), (50.0, 40.0), (100.0, 100.0)]);
        assert_eq!(e.crop, Some(RectF::new(100.0, 100.0, 700.0, 400.0)));
        e.key(Key::Enter, Mods::default());
        assert_eq!(e.doc.crop, RectF::new(100.0, 100.0, 700.0, 400.0));
        assert_eq!(e.view.image, e.doc.crop);
        e.undo();
        assert_eq!(e.doc.crop, RectF::new(0.0, 0.0, 800.0, 500.0));
        assert_eq!(e.view.image, e.doc.crop);
        e.set_tool(Tool::Crop);
        stroke(&mut e, &[(800.0, 500.0), (400.0, 300.0)]);
        e.key(Key::Escape, Mods::default());
        assert_eq!(e.doc.crop, RectF::new(0.0, 0.0, 800.0, 500.0));
    }

    #[test]
    fn ctrl_wheel_zooms_at_pointer() {
        let mut e = ed();
        let anchor = v(&e, 400.0, 250.0);
        e.wheel(
            anchor,
            120.0,
            Mods {
                ctrl: true,
                shift: false,
            },
            false,
        );
        assert_eq!(e.view.zoom, 1.25);
        let back = e.view.to_image(anchor);
        assert!((back.x - 400.0).abs() < 0.5 && (back.y - 250.0).abs() < 0.5);
        // Now the image overflows: plain wheel scrolls.
        let before = e.view.scroll;
        e.wheel(anchor, -120.0, Mods::default(), false);
        assert!(e.view.scroll.y > before.y);
    }

    #[test]
    fn ruler_snaps_ink() {
        let mut e = ed();
        e.toggle_ruler(false);
        let mut r = e.ruler.unwrap();
        r.angle = 0.0;
        e.ruler = Some(r);
        let (a, _) = r.edge();
        // Start near the edge, wander off: the stroke follows the edge.
        stroke(
            &mut e,
            &[
                (a.x + 20.0, a.y - 5.0),
                (a.x + 60.0, a.y - 30.0),
                (a.x + 100.0, a.y + 10.0),
            ],
        );
        let Item::Stroke(s) = &*e.doc.items[0] else {
            panic!()
        };
        assert!(s.points.iter().all(|p| (p.y - a.y).abs() < 1e-3));
        // Dragging inside the ruler body moves it.
        let c = r.center;
        stroke(&mut e, &[(c.x, c.y + 10.0), (c.x + 30.0, c.y + 10.0)]);
        assert_eq!(e.ruler.unwrap().center, Pt::new(c.x + 30.0, c.y));
        assert_eq!(e.doc.items.len(), 1);
    }

    #[test]
    fn erase_all_keeps_redactions() {
        let mut e = ed();
        stroke(&mut e, &[(10.0, 10.0), (60.0, 60.0)]);
        e.change(|d| d.add_redactions(&[RectF::new(0.0, 0.0, 5.0, 5.0)], None) > 0);
        e.erase_all();
        assert_eq!(e.doc.items.len(), 1);
        assert!(!e.doc.has_markup());
    }

    #[test]
    fn emoji_inserted_at_view_centre() {
        let mut e = ed();
        e.insert_emoji("\u{1F525}");
        let (f, _) = e.adorner().unwrap();
        assert_eq!(f.center(), Pt::new(400.0, 250.0));
        assert!(matches!(e.tool, Tool::Shape(_)));
    }

    #[test]
    fn script_parsing() {
        let ops = parse_script(
            "# test\ntool pen\ncolor #00FF00\ndrag 1 2 3 4 5 6\ncmd undo\nkey enter\n",
        );
        assert_eq!(ops[0], Op::Tool(Tool::Pen));
        assert_eq!(ops[1], Op::Color(Rgba::rgb(0x00FF00)));
        assert_eq!(
            ops[2],
            Op::Drag(vec![
                Pt::new(1.0, 2.0),
                Pt::new(3.0, 4.0),
                Pt::new(5.0, 6.0)
            ])
        );
        assert_eq!(ops[3], Op::Command("undo".into()));
        assert_eq!(ops[4], Op::Key(Key::Enter));
    }
}
