//! The screenshot editor inside the main window (and extra windows when
//! "Multiple windows" is on): the ink toolbar in the middle of the top bar,
//! the command bar on its right, and the canvas below.
//!
//! All state lives on the XAML thread, one `Win` per window. The drawing
//! logic is in `gravesnip_core::edit::tool::Editor`; this file turns XAML input
//! into calls on it and redraws according to the effects it returns.

use super::canvas::{Overlay, Surface};
use super::editor_xaml as ex;
use super::markup::{find, load, set_visible};
use crate::capture::Frame;
use crate::strings::{tr, S};
use gravesnip_core::edit::doc::{Align, Item};
use gravesnip_core::edit::shape::Kind;
use gravesnip_core::edit::tool::{Button, Editor, Fx, Key, Mods, Op, Tool};
use gravesnip_core::edit::{Pt, RectF, Rgba};
use gravesnip_xaml as x;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
use windows_core::Interface;

#[allow(non_snake_case)]
mod native {
    use windows_core::{interface, IUnknown, HRESULT};

    // System XAML's ISwapChainPanelNative (windows.ui.xaml.media.dxinterop.h).
    // 63aad0b8-... is the WinUI 3 one, which Windows.UI.Xaml doesn't answer.
    #[interface("f92f19d2-3ade-45a6-a20c-f6f1ea90554b")]
    pub unsafe trait ISwapChainPanelNative: IUnknown {
        fn SetSwapChain(&self, chain: *mut core::ffi::c_void) -> HRESULT;
    }

    /// Shows `chain` in a SwapChainPanel.
    pub fn set_swap_chain(
        panel: &gravesnip_xaml::SwapChainPanel,
        chain: &windows::Win32::Graphics::Dxgi::IDXGISwapChain1,
    ) -> windows_core::Result<()> {
        use windows_core::Interface;
        let native: ISwapChainPanelNative = panel.cast()?;
        unsafe { native.SetSwapChain(chain.as_raw()).ok() }
    }
}
use native::set_swap_chain;

/// Width breakpoints of the original layout (DIPs).
const WIDE: f64 = 1024.0;
const COMPACT: f64 = 832.0;
const TINY: f64 = 660.0;

/// A named colour palette (see `editor_xaml`).
type Palette = [(S, u32)];

pub(super) struct Win {
    pub hwnd: HWND,
    pub ed: Editor,
    pub surface: Surface,
    /// The file the image came from, if any.
    pub path: Option<PathBuf>,
    page: x::FrameworkElement,
    ink: x::FrameworkElement,
    cmd: x::FrameworkElement,
    body: x::FrameworkElement,
    panel: x::SwapChainPanel,
    composed: Option<(u64, Option<usize>)>,
    pub dirty: bool,
    scale: f32,
    has_chain: bool,
    pressed: bool,
    /// Text actions mode and its OCR result (word, box in image space).
    scanning: bool,
    pub words: Option<Vec<(String, RectF)>>,
    pub ocr_text: String,
    pub qr: Vec<String>,
    shape_kind: Kind,
    compact: Option<u8>,
    toast_seq: u64,
    pub share_token: Option<i64>,
    script: Option<String>,
    text_box: Option<x::TextBox>,
}

thread_local! {
    static WINS: RefCell<Vec<Win>> = const { RefCell::new(Vec::new()) };
    static RENDERING: Cell<bool> = const { Cell::new(false) };
}

fn key(h: HWND) -> isize {
    h.0 as isize
}

/// Runs `f` on a window's editor. Returns None if there is none or it is
/// busy (a XAML event fired while the editor was being changed).
pub(super) fn with<R>(h: isize, f: impl FnOnce(&mut Win) -> R) -> Option<R> {
    WINS.with(|ws| {
        let mut ws = ws.try_borrow_mut().ok()?;
        let w = ws.iter_mut().find(|w| key(w.hwnd) == h)?;
        Some(f(w))
    })
}

/// Any editor or player window with work that closing would lose (what
/// the ask-to-save prompt covers). XAML thread only.
pub fn any_unsaved() -> bool {
    let hs: Vec<HWND> = WINS.with(|ws| {
        ws.try_borrow()
            .map(|ws| ws.iter().map(|w| w.hwnd).collect())
            .unwrap_or_default()
    });
    hs.into_iter().any(needs_save)
}

pub fn has_doc(hwnd: HWND) -> bool {
    WINS.with(|ws| ws.borrow().iter().any(|w| w.hwnd == hwnd))
}

/// The window shows an image or a recording.
pub fn has_content(hwnd: HWND) -> bool {
    has_doc(hwnd) || super::player::has_video(hwnd)
}

/// Unsaved work in the window (edits, or a recording not yet saved) that
/// the ask-to-save setting covers.
fn needs_save(hwnd: HWND) -> bool {
    let edited = with(key(hwnd), |w| {
        w.ed.history.dirty() && w.ed.history.can_undo()
    })
    .unwrap_or(false);
    (edited || super::player::unsaved(hwnd)) && crate::app::settings().ask_to_save_edited
}

impl Win {
    pub(super) fn el<T: Interface>(&self, name: &str) -> Option<T> {
        find::<T>(&self.ink, name)
            .or_else(|| find::<T>(&self.cmd, name))
            .or_else(|| find::<T>(&self.body, name))
    }

    pub(super) fn vis(&self, name: &str, on: bool) {
        for r in [&self.ink, &self.cmd, &self.body] {
            if find::<x::UIElement>(r, name).is_some() {
                set_visible(r, name, on);
                return;
            }
        }
    }

    fn enable(&self, name: &str, on: bool) {
        if let Some(c) = self.el::<x::Control>(name) {
            let _ = c.SetIsEnabled(on);
        }
    }

    fn mods() -> Mods {
        unsafe {
            Mods {
                shift: GetKeyState(VK_SHIFT.0 as i32) < 0,
                ctrl: GetKeyState(VK_CONTROL.0 as i32) < 0,
            }
        }
    }

    pub fn overlay(&self) -> Overlay {
        let sel = matches!(self.ed.tool, Tool::Shape(_) | Tool::Text) && self.ed.editing.is_none();
        Overlay {
            selection: if sel { self.ed.adorner() } else { None },
            crop: if self.ed.tool == Tool::Crop {
                self.ed.crop
            } else {
                None
            },
            words: if self.scanning {
                self.words
                    .as_ref()
                    .map(|w| w.iter().map(|(_, r)| *r).collect())
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
            eraser: self.ed.eraser(),
            ruler: self.ed.ruler,
            dark: super::is_dark(),
        }
    }

    /// Composes if the document changed, then presents.
    fn render(&mut self) {
        self.dirty = false;
        if !self.has_chain {
            return;
        }
        let want = (self.ed.version, self.ed.skip());
        if self.composed != Some(want) {
            if let Err(e) = self.surface.compose(&self.ed.doc, want.1) {
                crate::metrics::note("editor_compose_failed", &format!("{e:?}"));
            }
            self.composed = Some(want);
        }
        let live = self.ed.live();
        let ov = self.overlay();
        if let Err(e) = self
            .surface
            .present(&self.ed.view, &ov, self.scale, live.as_ref())
        {
            crate::metrics::note("editor_present_failed", &format!("{e:?}"));
        }
        self.sync_scrollbars();
        self.sync_text_box();
    }

    fn sync_scrollbars(&self) {
        let v = &self.ed.view;
        let (sx, sy) = v.can_scroll();
        let set = |name: &str, on: bool, min: f32, max: f32, page: f32, val: f32| {
            if let Some(sb) = self.el::<x::ScrollBar>(name) {
                let _ = sb.cast::<x::UIElement>().map(|e| {
                    e.SetVisibility(if on {
                        x::Visibility::Visible
                    } else {
                        x::Visibility::Collapsed
                    })
                });
                if on {
                    if let Ok(r) = sb.cast::<x::RangeBase>() {
                        let _ = r.SetMinimum(min as f64);
                        let _ = r.SetMaximum(max.max(min) as f64);
                        let _ = r.SetLargeChange(page as f64);
                        let _ = r.SetSmallChange(48.0 / v.zoom as f64);
                        let _ = r.SetValue(val as f64);
                    }
                    let _ = sb.SetViewportSize(page as f64);
                }
            }
        };
        let (pw, ph) = (v.vw / v.zoom, v.vh / v.zoom);
        set(
            "EdHScroll",
            sx,
            v.image.x,
            v.image.right() - pw,
            pw,
            v.scroll.x,
        );
        set(
            "EdVScroll",
            sy,
            v.image.y,
            v.image.bottom() - ph,
            ph,
            v.scroll.y,
        );
    }

    /// Keeps the text box overlay over the item being edited.
    fn sync_text_box(&self) {
        let Some(tb) = self.text_box.clone() else {
            return;
        };
        let Ok(ui) = tb.cast::<x::UIElement>() else {
            return;
        };
        let editing = self
            .ed
            .editing
            .and_then(|i| self.ed.doc.items.get(i))
            .and_then(|it| match &**it {
                Item::Text(t) => Some(t.clone()),
                _ => None,
            });
        match editing {
            None => {
                let _ = ui.SetVisibility(x::Visibility::Collapsed);
            }
            Some(t) => {
                let z = self.ed.view.zoom;
                let p = self.ed.view.to_view(t.frame.a);
                let _ = x::Canvas::SetLeft(&ui, p.x as f64);
                let _ = x::Canvas::SetTop(&ui, p.y as f64);
                if let Ok(fe) = tb.cast::<x::FrameworkElement>() {
                    let _ = fe.SetWidth((t.frame.rect().w * z).max(16.0) as f64);
                }
                let _ = tb.cast::<x::Control>().map(|c| {
                    let _ = c.SetFontSize((t.style.size * z) as f64);
                    if let Ok(ff) = x::FontFamily::CreateInstanceWithName(&t.style.font) {
                        let _ = c.SetFontFamily(&ff);
                    }
                    let _ = c.SetFontWeight(x::FontWeight {
                        weight: if t.style.bold { 700 } else { 400 },
                    });
                    let _ = c.SetFontStyle(if t.style.italic {
                        x::FontStyle::Italic
                    } else {
                        x::FontStyle::Normal
                    });
                    let col = t.style.color;
                    if let Ok(b) = x::SolidColorBrush::CreateInstanceWithColor(x::Color {
                        a: 255,
                        r: col.r,
                        g: col.g,
                        b: col.b,
                    }) {
                        let _ = c.SetForeground(&b);
                    }
                });
                let _ = tb.SetTextAlignment(match t.style.align {
                    Align::Left => x::TextAlignment::Left,
                    Align::Center => x::TextAlignment::Center,
                    Align::Right => x::TextAlignment::Right,
                });
                let _ = ui.SetVisibility(x::Visibility::Visible);
            }
        }
    }

    /// Reflects editor state in the toolbars.
    /// Rings the swatch of each palette that matches the current colour.
    pub fn sync_swatches(&self) {
        let b = &self.ed.brushes;
        let sets: [(&str, &Palette, Rgba); 6] = [
            ("EdPenC", &ex::PALETTE, b.pen),
            ("EdHlC", &ex::HIGHLIGHTS, b.highlighter),
            ("EdFillC", &ex::PALETTE, b.fill),
            ("EdOutlineC", &ex::PALETTE, b.outline),
            ("EdTextColorC", &ex::PALETTE, b.text.color),
            ("EdTextHlC", &ex::HIGHLIGHTS, b.text.highlight),
        ];
        for (prefix, colors, cur) in sets {
            for (i, (_, c)) in colors.iter().enumerate() {
                let on = Rgba::rgb(*c) == Rgba { a: 255, ..cur };
                self.vis(&format!("{prefix}{i}R"), on && cur.a > 0);
            }
            self.vis(&format!("{prefix}TR"), cur.a == 0);
        }
    }

    pub fn sync_tools(&self) {
        let t = &self.ed.tool;
        let sel = |n: &str, on: bool| self.vis(&format!("{n}Sel"), on);
        sel("EdPen", *t == Tool::Pen);
        sel("EdHl", *t == Tool::Highlighter);
        sel("EdEraser", *t == Tool::Eraser);
        sel("EdShapes", matches!(t, Tool::Shape(_)));
        sel("EdText", *t == Tool::Text);
        sel("EdCrop", *t == Tool::Crop);
        sel("EdScan", self.scanning);
        for n in ["EdPen", "EdHl", "EdEraser"] {
            self.vis(&format!("{n}Chev"), false);
        }
        match t {
            Tool::Pen => self.vis("EdPenChev", true),
            Tool::Highlighter => self.vis("EdHlChev", true),
            Tool::Eraser => self.vis("EdEraserChev", true),
            _ => {}
        }
        let kind = match t {
            Tool::Shape(k) => Some(k.clone()),
            _ => None,
        };
        sel("EdShapeRect", kind == Some(Kind::Rectangle));
        sel("EdShapeOval", kind == Some(Kind::Oval));
        sel("EdShapeLine", kind == Some(Kind::Line));
        sel("EdShapeArrow", kind == Some(Kind::Arrow));
        self.vis("EdShapesBar", kind.is_some());
        self.vis("EdTextBar", *t == Tool::Text);
        self.vis("EdCropBar", *t == Tool::Crop);
        self.vis("EdActionsBar", self.scanning);
        self.sync_swatches();
        self.enable("EdUndo", self.ed.history.can_undo());
        self.enable("EdRedo", self.ed.history.can_redo());
        let b = &self.ed.brushes;
        let brush = |c: Rgba| {
            x::SolidColorBrush::CreateInstanceWithColor(x::Color {
                a: c.a,
                r: c.r,
                g: c.g,
                b: c.b,
            })
            .ok()
        };
        if let (Some(i), Some(br)) = (self.el::<x::FontIcon>("EdPenFill"), brush(b.pen)) {
            let _ = i.cast::<x::IconElement>().map(|e| e.SetForeground(&br));
        }
        if let (Some(i), Some(br)) = (self.el::<x::FontIcon>("EdHlFill"), brush(b.highlighter)) {
            let _ = i.cast::<x::IconElement>().map(|e| e.SetForeground(&br));
        }
        for (n, c) in [
            ("EdFillBar", b.fill),
            ("EdOutlineBar", b.outline),
            ("EdTextColorBar", b.text.color),
            ("EdTextHlBar", b.text.highlight),
        ] {
            if let (Some(r), Some(br)) = (self.el::<x::Rectangle>(n), brush(c)) {
                let _ = r.cast::<x::Shape>().map(|r| r.SetFill(&br));
            }
        }
        let ruler = if self.ed.ruler.is_some_and(|r| !r.protractor) {
            S::EdHideRuler
        } else {
            S::EdShowRuler
        };
        if let Some(m) = self.el::<x::MenuFlyoutItem>("EdRuler") {
            let _ = m.SetText(tr(ruler));
        }
    }

    /// Applies the effects of an input.
    pub fn apply(&mut self, fx: Fx, at: Option<Pt>) {
        if fx.redraw || fx.doc {
            self.dirty = true;
        }
        if fx.doc {
            self.sync_tools();
        }
        if fx.committed && crate::app::settings().auto_copy_changes {
            super::editor_cmds::copy_quiet(self);
        }
        if let Some(i) = fx.edit_text {
            self.begin_text(i);
        }
        if fx.context {
            self.context_menu(at.unwrap_or_default());
        }
        if self.ed.editing.is_none() {
            self.drop_text_box();
        }
    }

    fn begin_text(&mut self, i: usize) {
        let Some(Item::Text(t)) = self.ed.doc.items.get(i).map(|x| (**x).clone()) else {
            return;
        };
        self.ed.brushes.text = t.style.clone();
        self.sync_text_style();
        self.sync_text_box();
        if let Some(tb) = self.new_text_box(&t.text) {
            let _ = tb
                .cast::<x::Control>()
                .map(|c| c.Focus(x::FocusState::Programmatic));
            let _ = tb.SelectAll();
        }
    }

    /// A fresh text box in the overlay canvas, in the current text colour
    /// (its focused look can only be set from markup).
    fn new_text_box(&mut self, text: &str) -> Option<x::TextBox> {
        self.drop_text_box();
        let tb: x::TextBox = load(&ex::text_box(u32::from_be_bytes([
            0,
            self.ed.brushes.text.color.r,
            self.ed.brushes.text.color.g,
            self.ed.brushes.text.color.b,
        ])))
        .ok()?
        .cast()
        .ok()?;
        let canvas = self.el::<x::Panel>("EdOverlay")?;
        canvas
            .Children()
            .ok()?
            .Append(&tb.cast::<x::UIElement>().ok()?)
            .ok()?;
        let _ = tb.SetText(text);
        let h = key(self.hwnd);
        let _ = tb
            .TextChanged(move |_, _| {
                with(h, |w| w.text_changed());
            })
            .map(|r| r.forget());
        self.text_box = Some(tb.clone());
        self.sync_text_box();
        Some(tb)
    }

    fn drop_text_box(&mut self) {
        if let (Some(tb), Some(canvas)) = (self.text_box.take(), self.el::<x::Panel>("EdOverlay")) {
            if let (Ok(c), Ok(e)) = (canvas.Children(), tb.cast::<x::UIElement>()) {
                let mut i = 0u32;
                if c.IndexOf(&e, &mut i).unwrap_or(false) {
                    let _ = c.RemoveAt(i);
                }
            }
        }
    }

    /// Text toolbar controls from the current text style.
    fn sync_text_style(&self) {
        let st = &self.ed.brushes.text;
        if let Some(c) = self.el::<x::Selector>("EdFontName") {
            let i = ex::FONTS
                .iter()
                .position(|f| *f == st.font)
                .map(|i| i as i32)
                .unwrap_or(-1);
            let _ = c.SetSelectedIndex(i);
        }
        if let Some(c) = self.el::<x::Selector>("EdFontSize") {
            let i = ex::FONT_SIZES
                .iter()
                .position(|s| *s as f32 == st.size)
                .map(|i| i as i32)
                .unwrap_or(-1);
            let _ = c.SetSelectedIndex(i);
        }
        for (n, on) in [
            ("EdBold", st.bold),
            ("EdItalic", st.italic),
            ("EdUnderline", st.underline),
        ] {
            if let Some(t) = self.el::<x::ToggleButton>(n) {
                let _ = t.SetIsChecked(Some(on));
            }
        }
        if let Some(i) = self.el::<x::FontIcon>("EdAlignIcon") {
            let g = match st.align {
                Align::Left => 0xE8E4,
                Align::Center => 0xE8E3,
                Align::Right => 0xE8E2,
            };
            let _ = i.SetGlyph(&char::from_u32(g).unwrap().to_string());
        }
    }

    fn context_menu(&self, at: Pt) {
        let p = x::Point { x: at.x, y: at.y };
        let name =
            if self.ed.selection.is_some() && matches!(self.ed.tool, Tool::Shape(_) | Tool::Text) {
                "EdShapeMenu"
            } else {
                "EdCanvasMenu"
            };
        if let (Some(m), Ok(target)) = (
            self.el::<x::MenuFlyout>(name),
            self.el::<x::UIElement>("EdInput").ok_or(()),
        ) {
            let _ = m.cast::<x::IMenuFlyout2>().map(|m| m.ShowAt(&target, p));
        }
    }

    /// Text box contents changed: update the item and its height.
    fn text_changed(&mut self) {
        let Some(tb) = self.text_box.clone() else {
            return;
        };
        let text = tb.Text().map(|s| s.to_string()).unwrap_or_default();
        let style = self.ed.brushes.text.clone();
        let Some(Item::Text(mut t)) = self
            .ed
            .editing
            .and_then(|i| self.ed.doc.items.get(i))
            .map(|x| (**x).clone())
        else {
            return;
        };
        t.text = text.clone();
        t.style = style.clone();
        let h = self.surface.text_height(&t);
        self.ed.update_text(&text, &style, h);
        self.dirty = true;
    }

    /// Breakpoints: Edit in Paint label, compact layout with the ink
    /// toolbar at the bottom, Edit in Paint hidden when very narrow.
    fn layout(&mut self, width: f64) {
        let mode = if width >= WIDE {
            0
        } else if width >= COMPACT {
            1
        } else if width >= TINY {
            2
        } else {
            3
        };
        if self.compact == Some(mode) {
            return;
        }
        self.compact = Some(mode);
        self.vis("EdPaintText", mode == 0);
        if let Some(b) = self.el::<x::FrameworkElement>("EdPaint") {
            let _ = b.SetMaxWidth(if mode == 0 { 174.0 } else { 40.0 });
        }
        self.vis("EdPaint", mode < 3);
        let compact = mode >= 2;
        let middle = find::<x::Panel>(&self.page, "EditorMiddle");
        let bottom = self.el::<x::Panel>("EdCompact");
        let (Some(middle), Some(bottom), Ok(ink)) =
            (middle, bottom, self.ink.cast::<x::UIElement>())
        else {
            return;
        };
        let (from, to) = if compact {
            (&middle, &bottom)
        } else {
            (&bottom, &middle)
        };
        if let (Ok(fc), Ok(tc)) = (from.Children(), to.Children()) {
            let mut idx = 0u32;
            if fc.IndexOf(&ink, &mut idx).unwrap_or(false) {
                let _ = fc.RemoveAt(idx);
                let _ = tc.Append(&ink);
            }
        }
        self.vis("EdCompact", compact);
    }

    pub fn toast(&mut self, text: &str) {
        if let Some(t) = self.el::<x::TextBlock>("EdToastText") {
            let _ = t.SetText(text);
        }
        self.vis("EdToast", true);
        self.toast_seq += 1;
        let (h, seq) = (key(self.hwnd), self.toast_seq);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(4));
            super::run(move || {
                with(h, |w| {
                    if w.toast_seq == seq {
                        w.vis("EdToast", false);
                    }
                });
            });
        });
    }

    pub fn set_tool(&mut self, t: Tool) {
        if self.scanning {
            self.scanning = false;
        }
        let fx = self.ed.set_tool(t);
        self.apply(fx, None);
        self.sync_tools();
    }

    /// Clicking the selected pen, highlighter or eraser again opens its
    /// options, like the Windows ink toolbar.
    fn tool_click(&mut self, t: Tool, button: &str) {
        if self.ed.tool == t && !self.scanning {
            if let Some(b) = self.el::<x::FrameworkElement>(button) {
                let _ = x::FlyoutBase::ShowAttachedFlyout(&b);
            }
            return;
        }
        self.set_tool(t);
    }

    /// The edited, cropped image.
    pub fn export(&mut self) -> Option<Frame> {
        self.finish_text();
        let want = (self.ed.version, self.ed.skip());
        if self.composed != Some(want) {
            self.surface.compose(&self.ed.doc, want.1).ok()?;
            self.composed = Some(want);
        }
        self.surface.export(self.ed.doc.crop).ok()
    }

    pub fn finish_text(&mut self) {
        if self.ed.editing.is_some() {
            let fx = self.ed.finish_text();
            self.apply(fx, None);
        }
    }

    /// The scan text toggle.
    fn toggle_scan(&mut self) {
        if self.scanning {
            self.scanning = false;
            let fx = self.ed.set_tool(Tool::Pen);
            self.apply(fx, None);
            self.sync_tools();
            return;
        }
        let fx = self.ed.set_tool(Tool::None);
        self.apply(fx, None);
        self.scanning = true;
        self.sync_tools();
        self.dirty = true;
        if self.words.is_none() {
            super::editor_cmds::start_ocr(self);
        }
    }
}

/// Shows the tool's cursor over the canvas. XAML islands have no cursor
/// API for system XAML, so the Win32 cursor is set after each pointer
/// event; XAML resets it on the next WM_SETCURSOR, before the next move.
fn set_cursor(c: gravesnip_core::edit::tool::Cursor) {
    use gravesnip_core::edit::tool::Cursor as C;
    use windows::Win32::UI::WindowsAndMessaging::{
        LoadCursorW, SetCursor, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_SIZEALL,
        IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    };
    let id = match c {
        C::Arrow => IDC_ARROW,
        C::Cross => IDC_CROSS,
        C::Move => IDC_SIZEALL,
        C::SizeNS => IDC_SIZENS,
        C::SizeWE => IDC_SIZEWE,
        C::SizeNWSE => IDC_SIZENWSE,
        C::SizeNESW => IDC_SIZENESW,
        C::IBeam => IDC_IBEAM,
        C::Hand => IDC_HAND,
    };
    unsafe {
        if let Ok(h) = LoadCursorW(None, id) {
            SetCursor(Some(h));
        }
    }
}

fn panel_point(
    sender: &windows_core::Ref<windows_core::IInspectable>,
    a: &x::PointerRoutedEventArgs,
) -> Option<(Pt, x::PointerPoint)> {
    let el: x::UIElement = sender.as_ref()?.cast().ok()?;
    let pp = a.GetCurrentPoint(&el).ok()?;
    let p = pp.Position().ok()?;
    Some((Pt::new(p.x, p.y), pp))
}

fn mods_of(a: &x::PointerRoutedEventArgs) -> Mods {
    let m = a.KeyModifiers().map(|m| m.0).unwrap_or(0);
    Mods {
        ctrl: m & 1 != 0,
        shift: m & 4 != 0,
    }
}

/// Wires a click on a button or menu item.
fn click(root: &x::FrameworkElement, name: &str, h: isize, f: fn(&mut Win)) {
    let run = move || {
        with(h, f);
    };
    if let Some(b) = find::<x::ButtonBase>(root, name) {
        if let Ok(r) = b.Click(move |_, _| run()) {
            r.forget();
        }
    } else if let Some(m) = find::<x::MenuFlyoutItem>(root, name) {
        if let Ok(r) = m.Click(move |_, _| run()) {
            r.forget();
        }
    }
}

/// Wires a click whose work must happen outside the editor borrow (modal
/// dialogs).
fn click_free(root: &x::FrameworkElement, name: &str, h: isize, f: fn(isize)) {
    if let Some(b) = find::<x::ButtonBase>(root, name) {
        if let Ok(r) = b.Click(move |_, _| f(h)) {
            r.forget();
        }
    } else if let Some(m) = find::<x::MenuFlyoutItem>(root, name) {
        if let Ok(r) = m.Click(move |_, _| f(h)) {
            r.forget();
        }
    }
}

fn slider(root: &x::FrameworkElement, name: &str, h: isize, f: fn(&mut Win, f32)) {
    if let Some(s) = find::<x::RangeBase>(root, name) {
        if let Ok(r) = s.ValueChanged(move |_, a| {
            if let Some(v) = a.as_ref().and_then(|a| a.NewValue().ok()) {
                with(h, |w| f(w, v as f32));
            }
        }) {
            r.forget();
        }
    }
}

fn swatch_clicks(
    root: &x::FrameworkElement,
    prefix: &str,
    colors: &'static [(S, u32)],
    h: isize,
    f: fn(&mut Win, Rgba),
) {
    for (i, (_, c)) in colors.iter().enumerate() {
        let c = Rgba::rgb(*c);
        if let Some(b) = find::<x::ButtonBase>(root, &format!("{prefix}{i}")) {
            if let Ok(r) = b.Click(move |_, _| {
                with(h, |w| {
                    f(w, c);
                    w.sync_swatches();
                });
            }) {
                r.forget();
            }
        }
    }
    if let Some(b) = find::<x::ButtonBase>(root, &format!("{prefix}T")) {
        if let Ok(r) = b.Click(move |_, _| {
            with(h, |w| {
                f(w, Rgba::TRANSPARENT);
                w.sync_swatches();
            });
        }) {
            r.forget();
        }
    }
}

fn wire(w: &Win) {
    let h = key(w.hwnd);
    let (ink, cmd, body) = (&w.ink, &w.cmd, &w.body);
    click(ink, "EdPen", h, |w| w.tool_click(Tool::Pen, "EdPen"));
    click(ink, "EdHl", h, |w| w.tool_click(Tool::Highlighter, "EdHl"));
    click(ink, "EdEraser", h, |w| {
        w.tool_click(Tool::Eraser, "EdEraser")
    });
    click(ink, "EdShapes", h, |w| {
        if matches!(w.ed.tool, Tool::Shape(_)) {
            w.set_tool(Tool::Pen);
        } else {
            w.set_tool(Tool::Shape(w.shape_kind.clone()));
        }
    });
    click(ink, "EdText", h, |w| {
        if w.ed.tool == Tool::Text {
            w.set_tool(Tool::Pen);
        } else {
            w.set_tool(Tool::Text);
        }
    });
    click(ink, "EdCrop", h, |w| {
        if w.ed.tool == Tool::Crop {
            let fx = w.ed.cancel_crop();
            w.apply(fx, None);
            w.set_tool(Tool::Pen);
        } else {
            w.set_tool(Tool::Crop);
        }
    });
    click(ink, "EdScan", h, |w| w.toggle_scan());
    click(ink, "EdUndo", h, |w| {
        let fx = w.ed.undo();
        w.apply(fx, None);
    });
    click(ink, "EdRedo", h, |w| {
        let fx = w.ed.redo();
        w.apply(fx, None);
    });
    click(ink, "EdEraseAll", h, |w| {
        let fx = w.ed.erase_all();
        if fx.doc {
            w.toast(tr(S::EdErasedAll));
        }
        w.apply(fx, None);
    });
    swatch_clicks(ink, "EdPenC", &ex::PALETTE, h, |w, c| {
        w.ed.brushes.pen = c;
        w.sync_tools();
    });
    swatch_clicks(ink, "EdHlC", &ex::HIGHLIGHTS, h, |w, c| {
        w.ed.brushes.highlighter = c;
        w.sync_tools();
    });
    slider(ink, "EdPenSize", h, |w, v| w.ed.brushes.pen_width = v);
    slider(ink, "EdHlSize", h, |w, v| {
        w.ed.brushes.highlighter_width = v
    });

    // Shapes toolbar.
    for (name, kind) in [
        ("EdShapeRect", Kind::Rectangle),
        ("EdShapeOval", Kind::Oval),
        ("EdShapeLine", Kind::Line),
        ("EdShapeArrow", Kind::Arrow),
    ] {
        if let Some(b) = find::<x::ButtonBase>(body, name) {
            if let Ok(r) = b.Click(move |_, _| {
                let kind = kind.clone();
                with(h, move |w| {
                    w.shape_kind = kind.clone();
                    w.set_tool(Tool::Shape(kind));
                });
            }) {
                r.forget();
            }
        }
    }
    for (i, (_, e)) in ex::EMOJI.iter().enumerate() {
        if let Some(b) = find::<x::ButtonBase>(body, &format!("EdEmoji{i}")) {
            if let Ok(r) = b.Click(move |_, _| {
                with(h, |w| {
                    if let Some(f) = w.el::<x::FlyoutBase>("EdEmojiFlyout") {
                        let _ = f.Hide();
                    }
                    let fx = w.ed.insert_emoji(e);
                    w.apply(fx, None);
                    w.sync_tools();
                });
            }) {
                r.forget();
            }
        }
    }
    swatch_clicks(body, "EdFillC", &ex::PALETTE, h, |w, c| {
        let a = if c.a == 0 {
            0
        } else {
            w.ed.brushes.fill.a.max(1)
        };
        w.ed.brushes.fill = c.with_alpha(if w.ed.brushes.fill.a == 0 && c.a != 0 {
            255
        } else {
            a
        });
        let fx = w.ed.restyle_selection();
        w.apply(fx, None);
        w.sync_tools();
    });
    swatch_clicks(body, "EdOutlineC", &ex::PALETTE, h, |w, c| {
        w.ed.brushes.outline = c.with_alpha(w.ed.brushes.outline.a.max(1));
        let fx = w.ed.restyle_selection();
        w.apply(fx, None);
        w.sync_tools();
    });
    slider(body, "EdFillOpacity", h, |w, v| {
        if w.ed.brushes.fill.a > 0 {
            w.ed.brushes.fill.a = (v * 2.55).round().clamp(1.0, 255.0) as u8;
            let fx = w.ed.restyle_selection();
            w.apply(fx, None);
        }
    });
    slider(body, "EdOutlineOpacity", h, |w, v| {
        w.ed.brushes.outline.a = (v * 2.55).round().clamp(1.0, 255.0) as u8;
        let fx = w.ed.restyle_selection();
        w.apply(fx, None);
    });
    slider(body, "EdOutlineWidth", h, |w, v| {
        w.ed.brushes.shape_width = v;
        let fx = w.ed.restyle_selection();
        w.apply(fx, None);
    });

    // Text toolbar.
    if let Some(c) = find::<x::Selector>(body, "EdFontName") {
        if let Ok(r) = c.SelectionChanged(move |s, _| {
            let i = s
                .as_ref()
                .and_then(|s| s.cast::<x::Selector>().ok())
                .and_then(|s| s.SelectedIndex().ok())
                .unwrap_or(-1);
            if i >= 0 {
                with(h, |w| {
                    w.ed.brushes.text.font = ex::FONTS[i as usize].to_string();
                    text_style_changed(w);
                });
            }
        }) {
            r.forget();
        }
    }
    if let Some(c) = find::<x::Selector>(body, "EdFontSize") {
        if let Ok(r) = c.SelectionChanged(move |s, _| {
            let i = s
                .as_ref()
                .and_then(|s| s.cast::<x::Selector>().ok())
                .and_then(|s| s.SelectedIndex().ok())
                .unwrap_or(-1);
            if i >= 0 {
                with(h, |w| {
                    w.ed.brushes.text.size = ex::FONT_SIZES[i as usize] as f32;
                    text_style_changed(w);
                });
            }
        }) {
            r.forget();
        }
    }
    for (name, which) in [("EdBold", 0u8), ("EdItalic", 1), ("EdUnderline", 2)] {
        if let Some(t) = find::<x::ButtonBase>(body, name) {
            if let Ok(r) = t.Click(move |s, _| {
                let on = s
                    .as_ref()
                    .and_then(|s| s.cast::<x::ToggleButton>().ok())
                    .and_then(|t| t.IsChecked().ok())
                    .unwrap_or(false);
                with(h, |w| {
                    let st = &mut w.ed.brushes.text;
                    match which {
                        0 => st.bold = on,
                        1 => st.italic = on,
                        _ => st.underline = on,
                    }
                    text_style_changed(w);
                });
            }) {
                r.forget();
            }
        }
    }
    for (name, a) in [
        ("EdAlignLeft", Align::Left),
        ("EdAlignCenter", Align::Center),
        ("EdAlignRight", Align::Right),
    ] {
        if let Some(m) = find::<x::MenuFlyoutItem>(body, name) {
            if let Ok(r) = m.Click(move |_, _| {
                with(h, |w| {
                    w.ed.brushes.text.align = a;
                    text_style_changed(w);
                });
            }) {
                r.forget();
            }
        }
    }
    swatch_clicks(body, "EdTextColorC", &ex::PALETTE, h, |w, c| {
        w.ed.brushes.text.color = c;
        text_style_changed(w);
    });
    swatch_clicks(body, "EdTextHlC", &ex::HIGHLIGHTS, h, |w, c| {
        w.ed.brushes.text.highlight = c;
        text_style_changed(w);
    });

    // Crop and text actions.
    click(body, "EdCropApply", h, |w| {
        let fx = w.ed.apply_crop();
        w.apply(fx, None);
        w.set_tool(Tool::Pen);
    });
    click(body, "EdCropCancel", h, |w| {
        let fx = w.ed.cancel_crop();
        w.apply(fx, None);
        w.set_tool(Tool::Pen);
    });
    click(body, "EdCopyText", h, super::editor_cmds::copy_all_text);
    click(body, "EdRedact", h, super::editor_cmds::quick_redact);
    click(
        body,
        "EdRedactRemove",
        h,
        super::editor_cmds::remove_redactions,
    );

    // Context menus.
    click(body, "EdMenuDelete", h, |w| {
        let fx = w.ed.delete_selection();
        w.apply(fx, None);
    });
    click(body, "EdMenuRotR", h, |w| {
        let fx = w.ed.rotate_selection(90.0);
        w.apply(fx, None);
    });
    click(body, "EdMenuRotL", h, |w| {
        let fx = w.ed.rotate_selection(-90.0);
        w.apply(fx, None);
    });
    click(body, "EdMenuRot180", h, |w| {
        let fx = w.ed.rotate_selection(180.0);
        w.apply(fx, None);
    });
    click_free(body, "EdMenuSave", h, |h| {
        super::editor_cmds::save_as(h);
    });
    click(body, "EdMenuCopy", h, super::editor_cmds::copy);
    click_free(body, "EdMenuShare", h, super::editor_cmds::share);
    click(body, "EdMenuVisual", h, super::editor_cmds::visual_search);

    // Command bar.
    click(cmd, "EdPaint", h, super::editor_cmds::edit_in_paint);
    click_free(cmd, "EdSave", h, |h| {
        super::editor_cmds::save_as(h);
    });
    click(cmd, "EdCopy", h, super::editor_cmds::copy);
    click_free(cmd, "EdShare", h, super::editor_cmds::share);
    click(cmd, "EdZoom100", h, |w| {
        let fx = w.ed.zoom_to(1.0);
        w.apply(fx, None);
    });
    click(cmd, "EdZoomIn", h, |w| {
        let z = w.ed.view.step_in();
        let fx = w.ed.zoom_to(z);
        w.apply(fx, None);
    });
    click(cmd, "EdZoomOut", h, |w| {
        let z = w.ed.view.step_out();
        let fx = w.ed.zoom_to(z);
        w.apply(fx, None);
    });
    click(cmd, "EdZoomFit", h, |w| {
        let fx = w.ed.zoom_fit();
        w.apply(fx, None);
    });
    click(cmd, "EdRuler", h, |w| {
        let fx = w.ed.toggle_ruler(false);
        w.apply(fx, None);
        w.sync_tools();
    });
    click(cmd, "EdProtractor", h, |w| {
        let fx = w.ed.toggle_ruler(true);
        w.apply(fx, None);
        w.sync_tools();
    });
    click(cmd, "EdVisual", h, super::editor_cmds::visual_search);
    click_free(cmd, "EdOpen", h, super::editor_cmds::open_file);
    click(cmd, "EdFolder", h, super::editor_cmds::open_folder);
    click_free(cmd, "EdPrint", h, super::editor_cmds::print);
    click_free(cmd, "EdSettings", h, |h| {
        super::home::settings_from(HWND(h as _))
    });

    // Canvas input.
    let panel = &w.panel;
    let Some(ui) = find::<x::UIElement>(body, "EdInput") else {
        return;
    };
    let _ = ui
        .PointerPressed(move |s, a| {
            let Some(a) = a.as_ref() else { return };
            let Some((p, pp)) = panel_point(&s, a) else {
                return;
            };
            let props = pp.Properties().ok();
            let b = match props {
                Some(pr) if pr.IsRightButtonPressed().unwrap_or(false) => Button::Right,
                Some(pr) if pr.IsMiddleButtonPressed().unwrap_or(false) => Button::Middle,
                _ => Button::Left,
            };
            if let (Some(el), Ok(ptr)) = (
                s.as_ref().and_then(|s| s.cast::<x::UIElement>().ok()),
                a.Pointer(),
            ) {
                let _ = el.CapturePointer(&ptr);
            }
            let m = mods_of(a);
            with(h, |w| {
                w.pressed = b != Button::Right;
                let fx = w.ed.pointer_down(p, m, b);
                w.apply(fx, Some(p));
                set_cursor(w.ed.cursor(p));
            });
            let _ = a.SetHandled(true);
        })
        .map(|r| r.forget());
    let _ = ui
        .PointerMoved(move |s, a| {
            let Some(a) = a.as_ref() else { return };
            let Some((p, _)) = panel_point(&s, a) else {
                return;
            };
            let m = mods_of(a);
            with(h, |w| {
                let fx = if w.pressed {
                    w.ed.pointer_move(p, m)
                } else {
                    w.ed.hover(p)
                };
                w.apply(fx, None);
                set_cursor(w.ed.cursor(p));
            });
        })
        .map(|r| r.forget());
    let up = move |s: windows_core::Ref<windows_core::IInspectable>,
                   a: windows_core::Ref<x::PointerRoutedEventArgs>| {
        let Some(a) = a.as_ref() else { return };
        let Some((p, _)) = panel_point(&s, a) else {
            return;
        };
        if let (Some(el), Ok(ptr)) = (
            s.as_ref().and_then(|s| s.cast::<x::UIElement>().ok()),
            a.Pointer(),
        ) {
            let _ = el.ReleasePointerCapture(&ptr);
        }
        let m = mods_of(a);
        with(h, |w| {
            if w.pressed {
                w.pressed = false;
                let fx = w.ed.pointer_up(p, m);
                w.apply(fx, Some(p));
                set_cursor(w.ed.cursor(p));
            }
        });
    };
    let _ = ui.PointerReleased(up).map(|r| r.forget());
    let _ = ui
        .PointerCaptureLost(move |_, _| {
            with(h, |w| {
                if w.pressed {
                    w.pressed = false;
                    let fx = w.ed.pointer_cancel();
                    w.apply(fx, None);
                }
            });
        })
        .map(|r| r.forget());
    let _ = ui
        .PointerExited(move |_, _| {
            with(h, |w| {
                if !w.pressed {
                    let fx = w.ed.pointer_exit();
                    w.apply(fx, None);
                }
            });
        })
        .map(|r| r.forget());
    let _ = ui
        .PointerWheelChanged(move |s, a| {
            let Some(a) = a.as_ref() else { return };
            let Some((p, pp)) = panel_point(&s, a) else {
                return;
            };
            let Ok(pr) = pp.Properties() else { return };
            let d = pr.MouseWheelDelta().unwrap_or(0) as f32;
            let horiz = pr.IsHorizontalMouseWheel().unwrap_or(false);
            let m = mods_of(a);
            with(h, |w| {
                // 120 per notch; scroll 48 view pixels per notch.
                let fx =
                    w.ed.wheel(p, if m.ctrl { d } else { d / 120.0 * 48.0 }, m, horiz);
                w.apply(fx, None);
            });
            let _ = a.SetHandled(true);
        })
        .map(|r| r.forget());
    if let Ok(fe) = panel.cast::<x::FrameworkElement>() {
        let _ = fe
            .SizeChanged(move |_, _| {
                with(h, |w| w.panel_resized());
            })
            .map(|r| r.forget());
    }
    let _ = panel
        .CompositionScaleChanged(move |_, _| {
            with(h, |w| w.panel_resized());
        })
        .map(|r| r.forget());
    for (name, horizontal) in [("EdHScroll", true), ("EdVScroll", false)] {
        if let Some(sb) = find::<x::RangeBase>(body, name) {
            let _ = sb
                .ValueChanged(move |_, a| {
                    let Some(v) = a.as_ref().and_then(|a| a.NewValue().ok()) else {
                        return;
                    };
                    with(h, |w| {
                        if horizontal {
                            w.ed.view.scroll.x = v as f32;
                        } else {
                            w.ed.view.scroll.y = v as f32;
                        }
                        w.ed.view.clamp();
                        w.dirty = true;
                    });
                })
                .map(|r| r.forget());
        }
    }
    let _ = w
        .page
        .SizeChanged(move |_, a| {
            let Some(width) = a
                .as_ref()
                .and_then(|a| a.NewSize().ok())
                .map(|s| s.width as f64)
            else {
                return;
            };
            with(h, |w| w.layout(width));
        })
        .map(|r| r.forget());
    if let Ok(ui) = w.page.cast::<x::UIElement>() {
        let _ = ui
            .KeyDown(move |_, a| {
                let Some(a) = a.as_ref() else { return };
                let k = a.Key().map(|k| k.0).unwrap_or(0);
                if on_key(h, k) {
                    let _ = a.SetHandled(true);
                }
            })
            .map(|r| r.forget());
    }
}

fn text_style_changed(w: &mut Win) {
    if w.ed.editing.is_some() {
        let color_changed = w.text_box.is_some()
            && w.ed
                .editing
                .and_then(|i| w.ed.doc.items.get(i))
                .is_some_and(
                    |it| matches!(&**it, Item::Text(t) if t.style.color != w.ed.brushes.text.color),
                );
        w.text_changed();
        if color_changed {
            let text = w
                .text_box
                .as_ref()
                .and_then(|t| t.Text().ok())
                .map(|s| s.to_string())
                .unwrap_or_default();
            if let Some(tb) = w.new_text_box(&text) {
                let _ = tb
                    .cast::<x::Control>()
                    .map(|c| c.Focus(x::FocusState::Programmatic));
            }
        }
        w.sync_text_box();
    } else if let Some(i) = w.ed.selection {
        let st = w.ed.brushes.text.clone();
        let fx = w.ed.change(|d| match &*d.items[i] {
            Item::Text(t) if t.style != st => {
                let mut t = t.clone();
                t.style = st;
                d.replace(i, Item::Text(t));
                true
            }
            _ => false,
        });
        w.apply(fx, None);
    }
    w.sync_text_style();
    w.sync_tools();
}

impl Win {
    fn panel_resized(&mut self) {
        let Ok(fe) = self.panel.cast::<x::FrameworkElement>() else {
            return;
        };
        let (w, h) = (
            fe.ActualWidth().unwrap_or(0.0) as f32,
            fe.ActualHeight().unwrap_or(0.0) as f32,
        );
        if w < 1.0 || h < 1.0 {
            return;
        }
        let scale = self.panel.CompositionScaleX().unwrap_or(1.0).max(0.1);
        self.scale = scale;
        let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
        if !self.has_chain {
            match self.surface.create_swap_chain(pw, ph) {
                Ok(chain) => match set_swap_chain(&self.panel, &chain) {
                    Ok(()) => {
                        self.has_chain = true;
                        crate::metrics::note(
                            "editor_swapchain",
                            &format!("{pw}x{ph} scale {scale}"),
                        );
                    }
                    Err(e) => {
                        crate::metrics::note("editor_set_swapchain_failed", &format!("{e:?}"))
                    }
                },
                Err(e) => crate::metrics::note("editor_swapchain_failed", &format!("{e:?}")),
            }
        } else {
            let _ = self.surface.resize(pw, ph);
        }
        let _ = self.surface.set_scale(scale);
        let fx = self.ed.resize(w, h);
        self.apply(fx, None);
        if self.has_chain {
            if let Some(path) = self.script.take() {
                let h = key(self.hwnd);
                super::run(move || run_script(h, &path));
            }
        }
    }
}

/// Keyboard shortcuts. Returns true when handled.
fn on_key(h: isize, k: i32) -> bool {
    let m = Win::mods();
    let typing = with(h, |w| w.ed.editing.is_some()).unwrap_or(false);
    with(h, |w| {
        let editing = w.ed.editing.is_some();
        // While typing, the text box gets everything except these.
        if editing {
            return match (m.ctrl, k) {
                (false, 27) => {
                    w.finish_text();
                    true
                }
                (true, 66) | (true, 73) | (true, 85) => {
                    let st = &mut w.ed.brushes.text;
                    match k {
                        66 => st.bold = !st.bold,
                        73 => st.italic = !st.italic,
                        _ => st.underline = !st.underline,
                    }
                    text_style_changed(w);
                    true
                }
                _ => false,
            };
        }
        let fx = match (m.ctrl, k) {
            (true, 90) => w.ed.undo(),
            (true, 89) => w.ed.redo(),
            (true, 48) | (true, 96) => w.ed.zoom_to(1.0),
            (true, 49) | (true, 97) => w.ed.zoom_fit(),
            (true, 107) | (true, 187) => {
                let z = w.ed.view.step_in();
                w.ed.zoom_to(z)
            }
            (true, 109) | (true, 189) => {
                let z = w.ed.view.step_out();
                w.ed.zoom_to(z)
            }
            (true, 82) => {
                let fx = w.ed.toggle_ruler(false);
                w.sync_tools();
                fx
            }
            (true, 66) => {
                w.set_tool(Tool::Pen);
                Fx::default()
            }
            (true, 72) => {
                w.set_tool(Tool::Highlighter);
                Fx::default()
            }
            (true, 69) => {
                w.set_tool(Tool::Eraser);
                Fx::default()
            }
            (true, 67) | (true, 45) => {
                super::editor_cmds::copy(w);
                Fx::default()
            }
            (false, 46) => w.ed.key(Key::Delete, m),
            (false, 27) => {
                let fx = w.ed.key(Key::Escape, m);
                if w.ed.tool == Tool::None && !w.scanning {
                    w.set_tool(Tool::Pen);
                }
                fx
            }
            (false, 13) => {
                let fx = w.ed.key(Key::Enter, m);
                if w.ed.tool == Tool::None && !w.scanning {
                    w.set_tool(Tool::Pen);
                }
                fx
            }
            (_, 37) => w.ed.key(Key::Left, m),
            (_, 38) => w.ed.key(Key::Up, m),
            (_, 39) => w.ed.key(Key::Right, m),
            (_, 40) => w.ed.key(Key::Down, m),
            _ => return false,
        };
        w.apply(fx, None);
        w.sync_tools();
        true
    })
    // Commands that open modal dialogs run outside the borrow.
    .unwrap_or(false)
        || match (m.ctrl, k) {
            (true, 83) => {
                super::editor_cmds::save_as(h);
                true
            }
            (true, 79) => {
                super::editor_cmds::open_file(h);
                true
            }
            (true, 80) => {
                super::editor_cmds::print(h);
                true
            }
            (true, 86) if !typing => paste(HWND(h as _)),
            _ => false,
        }
}

/// Ctrl+V: opens the image on the clipboard in this window (as a new,
/// unsaved image, asking to save the current one first). False when the
/// clipboard holds no image.
pub fn paste(hwnd: HWND) -> bool {
    let Some(f) = crate::clipboard::get_image(hwnd) else {
        return false;
    };
    load_into(hwnd, f, None);
    true
}

fn ensure_rendering() {
    if RENDERING.with(|r| r.replace(true)) {
        return;
    }
    let _ = x::CompositionTarget::Rendering(|_, _| {
        let hs: Vec<isize> = WINS.with(|ws| {
            ws.try_borrow()
                .map(|ws| ws.iter().filter(|w| w.dirty).map(|w| key(w.hwnd)).collect())
                .unwrap_or_default()
        });
        for h in hs {
            with(h, |w| w.render());
        }
    })
    .map(|r| r.forget());
}

/// Builds the editor UI into a window's page.
fn create(hwnd: HWND, frame: &Frame, path: Option<PathBuf>) -> windows_core::Result<()> {
    let page = super::home::page(hwnd)
        .ok_or_else(|| windows_core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    let ink = load(&ex::ink_bar())?;
    let cmd = load(&ex::command_bar())?;
    let body = load(&ex::body())?;
    for (host, el) in [
        ("EditorMiddle", &ink),
        ("EditorRight", &cmd),
        ("EditorBody", &body),
    ] {
        if let Some(p) = find::<x::Panel>(&page, host) {
            let c = p.Children()?;
            c.Clear()?;
            c.Append(&el.cast::<x::UIElement>()?)?;
        }
    }
    let panel: x::SwapChainPanel = find(&body, "EdPanel")
        .ok_or_else(|| windows_core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    let surface = Surface::new(frame)?;
    let fe: x::FrameworkElement = panel.cast()?;
    let (vw, vh) = (
        fe.ActualWidth().unwrap_or(0.0).max(800.0) as f32,
        fe.ActualHeight().unwrap_or(0.0).max(500.0) as f32,
    );
    let w = Win {
        hwnd,
        ed: Editor::new(frame.width, frame.height, vw, vh),
        surface,
        path,
        page,
        ink,
        cmd,
        body,
        panel,
        composed: None,
        dirty: true,
        scale: 1.0,
        has_chain: false,
        pressed: false,
        scanning: false,
        words: None,
        ocr_text: String::new(),
        qr: Vec::new(),
        shape_kind: Kind::Rectangle,
        compact: None,
        toast_seq: 0,
        share_token: None,
        script: None,
        text_box: None,
    };
    wire(&w);
    w.sync_tools();
    w.sync_text_style();
    WINS.with(|ws| ws.borrow_mut().push(w));
    ensure_rendering();
    Ok(())
}

/// Puts a new image into an existing editor.
fn replace(w: &mut Win, frame: &Frame, path: Option<PathBuf>) -> windows_core::Result<()> {
    let mut surface = Surface::new(frame)?;
    let ed = Editor::new(frame.width, frame.height, w.ed.view.vw, w.ed.view.vh);
    if w.has_chain {
        let (pw, ph) = (
            (w.ed.view.vw * w.scale).ceil() as u32,
            (w.ed.view.vh * w.scale).ceil() as u32,
        );
        let chain = surface.create_swap_chain(pw, ph)?;
        set_swap_chain(&w.panel, &chain)?;
        let _ = surface.set_scale(w.scale);
    }
    w.surface = surface;
    w.ed = ed;
    w.path = path;
    w.composed = None;
    w.scanning = false;
    w.words = None;
    w.qr.clear();
    w.dirty = true;
    if let Some(p) = w.el::<x::Panel>("EdQrBar") {
        let _ = p.Children().and_then(|c| c.Clear());
    }
    w.vis("EdQrBar", false);
    w.sync_tools();
    Ok(())
}

/// Opens `frame` in an editor window: the main window, or a new one when
/// "Multiple windows" is on and the main window already has an image.
pub fn open(frame: Frame, path: Option<PathBuf>) {
    let Some(main) = super::home::main_window() else {
        return;
    };
    let multi = crate::app::settings().multiple_windows;
    let hwnd = if multi && has_content(main) {
        super::home::new_window().unwrap_or(main)
    } else {
        main
    };
    load_into(hwnd, frame, path);
}

/// Loads an image into a given window, asking to save first if the
/// current one has unsaved edits.
pub(super) fn load_into(hwnd: HWND, frame: Frame, path: Option<PathBuf>) {
    let h = key(hwnd);
    let go = move || {
        let hwnd = HWND(h as _);
        super::player::drop_win(hwnd);
        let existing = with(h, |w| replace(w, &frame, path.clone()).is_ok());
        let ok = match existing {
            Some(ok) => ok,
            None => match create(hwnd, &frame, path) {
                Ok(()) => true,
                Err(e) => {
                    crate::metrics::note("editor_open_failed", &format!("{e:?}"));
                    false
                }
            },
        };
        if ok {
            super::home::show_editor(hwnd, true);
            super::show(hwnd);
            with(h, |w| {
                super::editor_cmds::start_qr(w);
                w.dirty = true;
            });
            if let Ok(s) = std::env::var("GRAVESNIP_EDITOR_SCRIPT") {
                // Runs once the canvas has its size (see panel_resized).
                with(h, |w| w.script = Some(s));
            }
        } else {
            open_failed(hwnd);
        }
    };
    ask_to_save(hwnd, go);
}

fn open_failed(hwnd: HWND) {
    let h = key(hwnd);
    if with(h, |w| w.toast(tr(S::EdOpenFailed))).is_none() {
        super::home::open();
    }
}

/// Runs `then` once unsaved work is dealt with: directly when there is
/// none (or the setting is off), otherwise after the Save / Don't save /
/// Cancel dialog (Cancel drops `then`).
pub(super) fn ask_to_save(hwnd: HWND, then: impl FnOnce() + Send + 'static) {
    let h = key(hwnd);
    if !needs_save(hwnd) {
        then();
        return;
    }
    let shown = (|| -> windows_core::Result<()> {
        let page = super::home::page(hwnd)
            .ok_or_else(|| windows_core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let xaml = format!(
            r#"<ContentDialog {ns} Title="{t}" PrimaryButtonText="{p}" SecondaryButtonText="{s}" CloseButtonText="{c}" DefaultButton="Primary" RequestedTheme="{theme}"><TextBlock Text="{body}" TextWrapping="Wrap"/></ContentDialog>"#,
            ns = super::markup::NS,
            t = super::markup::esc(tr(S::EdSaveTitle)),
            p = super::markup::esc(tr(S::EdSave)),
            s = super::markup::esc(tr(S::EdDontSave)),
            c = super::markup::esc(tr(S::EdCancel)),
            body = super::markup::esc(tr(S::EdSaveSubtitle)),
            theme = if super::is_dark() { "Dark" } else { "Light" },
        );
        let d: x::ContentDialog = x::XamlReader::Load(&xaml)?.cast()?;
        let root = page.cast::<x::IUIElement10>()?.XamlRoot()?;
        d.cast::<x::IUIElement10>()?.SetXamlRoot(&root)?;
        let then = std::sync::Mutex::new(Some(Box::new(then) as Box<dyn FnOnce() + Send>));
        d.ShowAsync()?.when(move |r| {
            let Ok(r) = r else { return };
            let Some(then) = then.lock().ok().and_then(|mut t| t.take()) else {
                return;
            };
            super::run(move || match r {
                x::ContentDialogResult::Primary => {
                    let saved = if super::player::has_video(HWND(h as _)) {
                        super::player::save_as(h)
                    } else {
                        super::editor_cmds::save_as(h)
                    };
                    if saved {
                        then();
                    }
                }
                x::ContentDialogResult::Secondary => then(),
                _ => {}
            });
        })?;
        Ok(())
    })();
    if shown.is_err() {
        // No dialog possible: don't lose work silently, keep the window.
        crate::metrics::note("editor_ask_failed", &format!("{shown:?}"));
    }
}

/// Called when a window is closing. Returns false to keep it open (the
/// save dialog closes it later).
pub fn confirm_close(hwnd: HWND) -> bool {
    let h = key(hwnd);
    if !needs_save(hwnd) {
        drop_win(hwnd);
        super::player::drop_win(hwnd);
        return true;
    }
    ask_to_save(hwnd, move || {
        let hwnd = HWND(h as _);
        drop_win(hwnd);
        super::player::drop_win(hwnd);
        super::home::forget(hwnd);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        }
    });
    false
}

/// Forgets the window's image (a recording replaces it).
pub(super) fn forget(hwnd: HWND) {
    drop_win(hwnd);
}

fn drop_win(hwnd: HWND) {
    WINS.with(|ws| {
        if let Ok(mut ws) = ws.try_borrow_mut() {
            ws.retain(|w| w.hwnd != hwnd);
        }
    });
}

/// Image file to editor; capture files get the border setting applied.
pub fn open_path(p: &Path) {
    let frame = crate::imaging::load(p);
    let path = p.to_path_buf();
    let capture = is_capture(p);
    super::run(move || match frame {
        Ok(f) => {
            let f = if capture { with_border(f) } else { f };
            open(f, Some(path));
        }
        Err(_) => {
            if let Some(main) = super::home::main_window() {
                super::home::show_view(main, super::home::content_view(main));
                super::show(main);
                open_failed(main);
            }
        }
    });
}

#[allow(dead_code)]
pub fn open_frame(f: Frame, path: Option<PathBuf>) {
    let f = with_border(f);
    super::run(move || open(f, path));
}

/// Files written by the resident for a capture: the temp copy or an
/// auto-saved screenshot from the last few minutes.
fn is_capture(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let dir = p.parent();
    let temp = crate::app::data_dir().join("temp");
    if dir == Some(temp.as_path()) && name.starts_with("capture-") {
        return true;
    }
    let shots = crate::app::screenshots_dir(&crate::app::settings());
    let recent = std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|d| d.as_secs() < 600);
    dir == Some(shots.as_path()) && name.starts_with("Screenshot ") && recent
}

fn with_border(f: Frame) -> Frame {
    let s = crate::app::settings();
    if !s.snip_outline {
        return f;
    }
    let c = Rgba::parse(&s.outline_color.0).unwrap_or(Rgba::rgb(0xE81123));
    let t = s.outline_thickness_clamped();
    add_border(f, c, t)
}

/// Draws a border of `t` pixels inside the image edge.
pub fn add_border(mut f: Frame, c: Rgba, t: u32) -> Frame {
    let t = t.min(f.width / 2).min(f.height / 2);
    for y in 0..f.height {
        for x in 0..f.width {
            if x < t || y < t || x >= f.width - t || y >= f.height - t {
                let i = (y * f.stride + x * 4) as usize;
                f.bgra[i..i + 4].copy_from_slice(&[c.b, c.g, c.r, 255]);
            }
        }
    }
    f
}

/// Test hook: runs an editor script (GRAVESNIP_EDITOR_SCRIPT) against the
/// controller, for checks on the hidden test desktop where there is no
/// mouse. Coordinates are image pixels.
fn run_script(h: isize, path: &str) {
    let Ok(src) = std::fs::read_to_string(path) else {
        return;
    };
    let ops = gravesnip_core::edit::tool::parse_script(&src);
    run_ops(h, ops, false);
}

/// Runs script ops; `wait` hands the rest to a timer so the UI thread can
/// deliver results (OCR, layout) in between.
fn run_ops(h: isize, ops: Vec<Op>, mut shift: bool) {
    let mut ops = ops.into_iter();
    while let Some(op) = ops.next() {
        if let Op::Wait(ms) = op {
            let rest: Vec<Op> = ops.collect();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(ms));
                super::run(move || run_ops(h, rest, shift));
            });
            return;
        }
        let free = with(h, |w| {
            let m = Mods { shift, ctrl: false };
            let v = |w: &Win, p: Pt| w.ed.view.to_view(p);
            match op {
                Op::Tool(t) => {
                    if t == Tool::None {
                        w.toggle_scan();
                    } else {
                        w.set_tool(t);
                    }
                }
                Op::Down(p) => {
                    let fx = w.ed.pointer_down(v(w, p), m, Button::Left);
                    w.apply(fx, None);
                }
                Op::Move(p) => {
                    let fx = w.ed.pointer_move(v(w, p), m);
                    w.apply(fx, None);
                }
                Op::Up(p) => {
                    let fx = w.ed.pointer_up(v(w, p), m);
                    w.apply(fx, None);
                }
                Op::Drag(pts) => {
                    let mut fx = w.ed.pointer_down(v(w, pts[0]), m, Button::Left);
                    for p in &pts[1..] {
                        fx = fx.or(w.ed.pointer_move(v(w, *p), m));
                    }
                    fx = fx.or(w.ed.pointer_up(v(w, pts[pts.len() - 1]), m));
                    w.apply(fx, None);
                }
                Op::Key(k) => {
                    let fx = w.ed.key(k, m);
                    w.apply(fx, None);
                }
                Op::Text(t) => {
                    if let Some(tb) = w.text_box.clone() {
                        let _ = tb.SetText(&t);
                    }
                    w.text_changed();
                }
                Op::Color(c) => match w.ed.tool {
                    Tool::Highlighter => w.ed.brushes.highlighter = c,
                    Tool::Shape(_) => w.ed.brushes.outline = c,
                    Tool::Text => w.ed.brushes.text.color = c,
                    _ => w.ed.brushes.pen = c,
                },
                Op::Width(x) => match w.ed.tool {
                    Tool::Highlighter => w.ed.brushes.highlighter_width = x,
                    Tool::Shape(_) => w.ed.brushes.shape_width = x,
                    _ => w.ed.brushes.pen_width = x,
                },
                Op::Shift(on) => shift = on,
                Op::Export(p) => {
                    if let Some(f) = w.export() {
                        let _ = crate::imaging::save(&f, Path::new(&p));
                    }
                }
                Op::Command(c) => return Some(c),
                Op::Wait(_) => {}
                Op::Capture(p) => {
                    // The canvas as shown, without the swap chain.
                    let (pw, ph) = (
                        (w.ed.view.vw * w.scale) as u32,
                        (w.ed.view.vh * w.scale) as u32,
                    );
                    let bg = if super::is_dark() {
                        Rgba::rgb(0x2C2C2C)
                    } else {
                        Rgba::rgb(0xF3F3F3)
                    };
                    let (live, ov) = (w.ed.live(), w.overlay());
                    let want = (w.ed.version, w.ed.skip());
                    if w.composed != Some(want) && w.surface.compose(&w.ed.doc, want.1).is_ok() {
                        w.composed = Some(want);
                    }
                    if let Ok(f) =
                        w.surface
                            .snapshot(&w.ed.view, &ov, w.scale, live.as_ref(), pw, ph, bg)
                    {
                        let _ = crate::imaging::save(&f, Path::new(&p));
                    }
                }
            }
            w.sync_tools();
            w.dirty = true;
            None
        })
        .flatten();
        if let Some(c) = free {
            super::editor_cmds::command(h, &c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn border_is_inside_the_image() {
        let f = Frame {
            width: 10,
            height: 6,
            stride: 40,
            bgra: vec![0; 240],
        };
        let b = add_border(f, Rgba::rgb(0xE81123), 2);
        let px = |x: u32, y: u32| {
            let i = (y * 40 + x * 4) as usize;
            [b.bgra[i], b.bgra[i + 1], b.bgra[i + 2], b.bgra[i + 3]]
        };
        assert_eq!(px(0, 0), [0x23, 0x11, 0xE8, 255]);
        assert_eq!(px(1, 3), [0x23, 0x11, 0xE8, 255]);
        assert_eq!(px(2, 2), [0, 0, 0, 0]);
        assert_eq!(px(8, 5), [0x23, 0x11, 0xE8, 255]);
    }
}
