//! Direct2D drawing of the overlay chrome: bars with an acrylic look,
//! buttons in their hover / pressed / checked / disabled states, menus,
//! the selection frame and handles, and quick markup ink. Everything draws
//! in physical pixels of one monitor window.

use super::ink::{self, ShapeKind, Stroke};
use super::layout::Id;
use super::style::{argb, Palette};
use crate::capture::Frame;
use gravesnip_core::geometry::{to_px, Rect};
use std::cell::RefCell;
use windows::core::{w, HSTRING};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::{Matrix3x2, Vector2};

pub fn c(argb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((argb >> 16) & 0xFF) as f32 / 255.0,
        g: ((argb >> 8) & 0xFF) as f32 / 255.0,
        b: (argb & 0xFF) as f32 / 255.0,
        a: (argb >> 24) as f32 / 255.0,
    }
}

pub fn rf(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

pub unsafe fn brush(rt: &ID2D1RenderTarget, argb: u32) -> Option<ID2D1SolidColorBrush> {
    rt.CreateSolidColorBrush(&c(argb), None).ok()
}

pub unsafe fn fill(rt: &ID2D1RenderTarget, r: D2D_RECT_F, radius: f32, argb: u32) {
    if argb >> 24 == 0 {
        return;
    }
    if let Some(b) = brush(rt, argb) {
        if radius > 0.0 {
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius,
                    radiusY: radius,
                },
                &b,
            );
        } else {
            rt.FillRectangle(&r, &b);
        }
    }
}

/// Strokes inside `r`, like a XAML border.
pub unsafe fn stroke(rt: &ID2D1RenderTarget, r: D2D_RECT_F, radius: f32, argb: u32, width: f32) {
    if argb >> 24 == 0 {
        return;
    }
    let h = width / 2.0;
    let r = D2D_RECT_F {
        left: r.left + h,
        top: r.top + h,
        right: r.right - h,
        bottom: r.bottom - h,
    };
    if let Some(b) = brush(rt, argb) {
        let rad = (radius - h).max(0.0);
        rt.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: rad,
                radiusY: rad,
            },
            &b,
            width,
            None,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    Icon,
    Text,
    Semibold,
}

/// Face, size in 1/100 px, centred.
type FormatKey = (Face, u32, bool);

/// Text formats by face, pixel size and alignment, made on first use.
pub struct Fonts {
    pub dw: IDWriteFactory,
    cache: RefCell<Vec<(FormatKey, IDWriteTextFormat)>>,
}

impl Fonts {
    pub fn new(dw: IDWriteFactory) -> Fonts {
        Fonts {
            dw,
            cache: RefCell::new(Vec::new()),
        }
    }

    pub fn get(&self, face: Face, px: f32, center: bool) -> Option<IDWriteTextFormat> {
        let key = (face, (px * 100.0) as u32, center);
        if let Some((_, f)) = self.cache.borrow().iter().find(|(k, _)| *k == key) {
            return Some(f.clone());
        }
        let (family, weight) = match face {
            Face::Icon => (
                HSTRING::from(crate::glyphs::font_family()),
                DWRITE_FONT_WEIGHT_NORMAL,
            ),
            Face::Text => (
                HSTRING::from("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_NORMAL,
            ),
            Face::Semibold => (
                HSTRING::from("Segoe UI Variable Text"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
            ),
        };
        let f = unsafe {
            self.dw.CreateTextFormat(
                &family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                px,
                w!(""),
            )
        }
        .ok()?;
        unsafe {
            let _ = f.SetTextAlignment(if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        self.cache.borrow_mut().push((key, f.clone()));
        Some(f)
    }

    /// Width and height of `s` at `px` pixels.
    pub fn measure(&self, face: Face, px: f32, s: &str) -> (f32, f32) {
        let Some(f) = self.get(face, px, false) else {
            return (0.0, 0.0);
        };
        let t: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&t, &f, 10000.0, 1000.0) else {
                return (0.0, 0.0);
            };
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            (m.widthIncludingTrailingWhitespace, m.height)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub unsafe fn draw(
        &self,
        rt: &ID2D1RenderTarget,
        face: Face,
        px: f32,
        s: &str,
        r: D2D_RECT_F,
        argb: u32,
        center: bool,
    ) {
        if s.is_empty() {
            return;
        }
        let (Some(f), Some(b)) = (self.get(face, px, center), brush(rt, argb)) else {
            return;
        };
        let t: Vec<u16> = s.encode_utf16().collect();
        rt.DrawText(
            &t,
            &f,
            &r,
            &b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

/// Everything a widget needs to draw itself.
pub struct Ctx<'a> {
    pub rt: &'a ID2D1RenderTarget,
    pub fonts: &'a Fonts,
    pub pal: &'a Palette,
    pub dpi: u32,
}

impl Ctx<'_> {
    pub fn px(&self, dip: f64) -> f32 {
        to_px(dip, self.dpi) as f32
    }
    pub fn pxf(&self, dip: f64) -> f32 {
        (dip * self.dpi as f64 / 96.0) as f32
    }
}

/// Bar background: the blurred frame under it, the acrylic tint, a faint
/// noise, then the border.
pub unsafe fn bar_background(
    cx: &Ctx,
    r: &Rect,
    radius: f64,
    blurred: Option<&Frame>,
    noise: Option<&Frame>,
) {
    let rt = cx.rt;
    let fr = rf(r);
    let rad = cx.pxf(radius);
    let Ok(factory) = rt.GetFactory() else { return };
    let Ok(geo) = factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
        rect: fr,
        radiusX: rad,
        radiusY: rad,
    }) else {
        return;
    };
    let Ok(layer) = rt.CreateLayer(None) else {
        return;
    };
    let params = D2D1_LAYER_PARAMETERS {
        contentBounds: fr,
        geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity: 1.0,
        ..Default::default()
    };
    rt.PushLayer(&params, &layer);
    let (tint, strength) = cx.pal.acrylic_tint();
    if let Some(b) = blurred.and_then(|f| bitmap(rt, f)) {
        rt.DrawBitmap(
            &b,
            Some(&fr),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        fill(rt, fr, 0.0, argb(strength, tint));
    } else {
        fill(rt, fr, 0.0, argb(1.0, tint));
    }
    if let Some(nb) = noise.and_then(|f| bitmap_premul(rt, f)) {
        let props = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        if let Ok(bb) = rt.CreateBitmapBrush(&nb, Some(&props), None) {
            rt.FillRectangle(&fr, &bb);
        }
    }
    rt.PopLayer();
    let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
    stroke(rt, fr, rad, cx.pal.bar_border(), 1.0);
}

pub unsafe fn bitmap(rt: &ID2D1RenderTarget, f: &Frame) -> Option<ID2D1Bitmap> {
    let bp = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    rt.CreateBitmap(
        D2D_SIZE_U {
            width: f.width,
            height: f.height,
        },
        Some(f.bgra.as_ptr() as _),
        f.stride,
        &bp,
    )
    .ok()
}

unsafe fn bitmap_premul(rt: &ID2D1RenderTarget, f: &Frame) -> Option<ID2D1Bitmap> {
    let bp = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    rt.CreateBitmap(
        D2D_SIZE_U {
            width: f.width,
            height: f.height,
        },
        Some(f.bgra.as_ptr() as _),
        f.stride,
        &bp,
    )
    .ok()
}

/// How a bar item looks right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub hover: bool,
    pub pressed: bool,
    pub checked: bool,
    pub disabled: bool,
    pub focused: bool,
}

fn disabled_text(p: &Palette) -> u32 {
    // TextFillColorDisabled. TUNE
    if p.dark {
        0x5DFF_FFFF
    } else {
        0x5C00_0000
    }
}

/// Subtle icon button (close, back, undo...).
pub unsafe fn subtle_button(cx: &Ctx, r: &Rect, glyph: &str, l: Look) {
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    let (bg, fg) = if l.disabled {
        (0, disabled_text(cx.pal))
    } else if l.pressed {
        (cx.pal.subtle_pressed(), cx.pal.subtle_pressed_text())
    } else if l.hover {
        (cx.pal.subtle_hover(), cx.pal.subtle_hover_text())
    } else {
        (0, cx.pal.text())
    };
    fill(cx.rt, fr, rad, bg);
    cx.fonts
        .draw(cx.rt, Face::Icon, cx.pxf(16.0), glyph, fr, fg, true);
    focus(cx, r, l, 4.0);
}

/// AccentToggleButton: subtle when off, accent fill when on.
pub unsafe fn toggle_button(cx: &Ctx, r: &Rect, glyph: &str, l: Look) {
    if !l.checked {
        return subtle_button(cx, r, glyph, l);
    }
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    let bg = if l.pressed {
        cx.pal.accent_fill_pressed()
    } else if l.hover {
        cx.pal.accent_fill_hover()
    } else {
        cx.pal.accent_fill()
    };
    fill(cx.rt, fr, rad, bg);
    cx.fonts.draw(
        cx.rt,
        Face::Icon,
        cx.pxf(16.0),
        glyph,
        fr,
        cx.pal.text_on_accent(),
        true,
    );
    focus(cx, r, l, 4.0);
}

/// Ink tool button on the markup bar: a subtle button whose selected state
/// has a light fill and a bar of the ink colour under the glyph.
pub unsafe fn ink_button(cx: &Ctx, r: &Rect, glyph: &str, l: Look, ink_rgb: Option<u32>) {
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    let bg = if l.pressed {
        cx.pal.subtle_pressed()
    } else if l.checked || l.hover {
        cx.pal.subtle_hover()
    } else {
        0
    };
    fill(cx.rt, fr, rad, bg);
    let mut g = fr;
    if ink_rgb.is_some() {
        g.bottom -= cx.pxf(4.0);
    }
    cx.fonts.draw(
        cx.rt,
        Face::Icon,
        cx.pxf(16.0),
        glyph,
        g,
        cx.pal.text(),
        true,
    );
    if let Some(rgb) = ink_rgb {
        let cxm = (fr.left + fr.right) / 2.0;
        let w = cx.pxf(16.0);
        let y = fr.bottom - cx.pxf(10.0);
        let bar = D2D_RECT_F {
            left: cxm - w / 2.0,
            top: y,
            right: cxm + w / 2.0,
            bottom: y + cx.pxf(3.0),
        };
        fill(cx.rt, bar, cx.pxf(1.5), 0xFF00_0000 | rgb);
        if rgb == 0xFFFFFF || rgb == 0x000000 {
            stroke(cx.rt, bar, cx.pxf(1.5), cx.pal.bar_border(), 1.0);
        }
    }
    if l.checked {
        // Accent pill on the left edge marks the active tool.
        let pill = D2D_RECT_F {
            left: fr.left + cx.pxf(2.0),
            top: fr.top + cx.pxf(12.0),
            right: fr.left + cx.pxf(5.0),
            bottom: fr.bottom - cx.pxf(12.0),
        };
        fill(cx.rt, pill, cx.pxf(1.5), cx.pal.accent_fill());
    }
    focus(cx, r, l, 4.0);
}

/// The Capture split button: accent main part with text, accent chevron
/// part, a thin divider between.
pub unsafe fn split_button(cx: &Ctx, main: &Rect, chevron: &Rect, label: &str, lm: Look, lc: Look) {
    let rad = cx.pxf(4.0);
    let all = rf(&main.union(chevron));
    fill(cx.rt, all, rad, cx.pal.accent_fill());
    for (r, l) in [(main, lm), (chevron, lc)] {
        let over = if l.pressed {
            argb(0.2, if cx.pal.dark { 0x000000 } else { 0xFFFFFF })
        } else if l.hover {
            argb(0.1, if cx.pal.dark { 0x000000 } else { 0xFFFFFF })
        } else {
            0
        };
        let mut fr = rf(r);
        if r == main {
            fr.right -= 0.0;
        }
        fill(cx.rt, fr, 0.0, over);
    }
    // Rounded outer corners stay accent: redraw the corners by clipping is
    // overkill at 4 px; the overlay above is square and only 10 % strong.
    let div = D2D_RECT_F {
        left: chevron.left as f32,
        top: chevron.top as f32 + cx.pxf(6.0),
        right: chevron.left as f32 + 1.0,
        bottom: chevron.bottom as f32 - cx.pxf(6.0),
    };
    fill(cx.rt, div, 0.0, argb(0.3, cx.pal.text_on_accent()));
    cx.fonts.draw(
        cx.rt,
        Face::Text,
        cx.pxf(14.0),
        label,
        rf(main),
        cx.pal.text_on_accent(),
        true,
    );
    cx.fonts.draw(
        cx.rt,
        Face::Icon,
        cx.pxf(12.0),
        crate::glyphs::CHEVRON_DOWN,
        rf(chevron),
        cx.pal.text_on_accent(),
        true,
    );
    focus(cx, main, lm, 4.0);
    focus(cx, chevron, lc, 4.0);
}

/// Combo-box-like dropdown: glyph or text at the left, chevron at the right.
pub unsafe fn dropdown(cx: &Ctx, r: &Rect, glyph: &str, text: &str, l: Look) {
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    let bg = if l.pressed {
        cx.pal.subtle_pressed()
    } else if l.hover {
        cx.pal.subtle_hover()
    } else {
        0
    };
    fill(cx.rt, fr, rad, bg);
    let left = fr.left + cx.pxf(12.0);
    if !glyph.is_empty() {
        let g = D2D_RECT_F {
            left,
            top: fr.top,
            right: left + cx.pxf(16.0),
            bottom: fr.bottom,
        };
        cx.fonts.draw(
            cx.rt,
            Face::Icon,
            cx.pxf(16.0),
            glyph,
            g,
            cx.pal.text(),
            true,
        );
    } else {
        let t = D2D_RECT_F {
            left,
            top: fr.top,
            right: fr.right - cx.pxf(28.0),
            bottom: fr.bottom,
        };
        cx.fonts.draw(
            cx.rt,
            Face::Text,
            cx.pxf(14.0),
            text,
            t,
            cx.pal.text(),
            false,
        );
    }
    let ch = D2D_RECT_F {
        left: fr.right - cx.pxf(24.0),
        top: fr.top,
        right: fr.right - cx.pxf(10.0),
        bottom: fr.bottom,
    };
    cx.fonts.draw(
        cx.rt,
        Face::Icon,
        cx.pxf(12.0),
        crate::glyphs::CHEVRON_DOWN,
        ch,
        cx.pal.text_secondary(),
        true,
    );
    focus(cx, r, l, 4.0);
}

/// The snip / record switch: a track with two 38 px columns and a knob
/// under the active one, with an accent indicator at its bottom.
pub unsafe fn kind_switch(cx: &Ctx, r: &Rect, record: bool, l: Look) {
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    fill(cx.rt, fr, rad, cx.pal.switch_track());
    stroke(cx.rt, fr, rad, cx.pal.switch_outer(), 1.0);
    let col = cx.pxf(38.0);
    let inset = (fr.right - fr.left - 2.0 * col) / 2.0;
    let snip = D2D_RECT_F {
        left: fr.left + inset,
        top: fr.top + 1.0,
        right: fr.left + inset + col,
        bottom: fr.bottom - 1.0,
    };
    let rec = D2D_RECT_F {
        left: snip.right,
        top: snip.top,
        right: snip.right + col,
        bottom: snip.bottom,
    };
    let knob = if record { rec } else { snip };
    fill(cx.rt, knob, rad, cx.pal.switch_knob());
    stroke(cx.rt, knob, rad, cx.pal.switch_knob_border(), 1.0);
    let iw = cx.pxf(16.0);
    let mid = (knob.left + knob.right) / 2.0;
    let ind = D2D_RECT_F {
        left: mid - iw / 2.0,
        top: knob.bottom - cx.pxf(1.0) - cx.pxf(3.0),
        right: mid + iw / 2.0,
        bottom: knob.bottom - cx.pxf(1.0),
    };
    fill(cx.rt, ind, cx.pxf(1.5), cx.pal.accent_fill());
    let on = cx.pal.text();
    let off = if l.hover {
        cx.pal.text()
    } else {
        cx.pal.text_secondary()
    };
    cx.fonts.draw(
        cx.rt,
        Face::Icon,
        cx.pxf(16.0),
        crate::glyphs::CAMERA,
        snip,
        if record { off } else { on },
        true,
    );
    cx.fonts.draw(
        cx.rt,
        Face::Icon,
        cx.pxf(16.0),
        crate::glyphs::VIDEO,
        rec,
        if record { on } else { off },
        true,
    );
    focus(cx, r, l, 4.0);
}

pub unsafe fn separator(cx: &Ctx, r: &Rect) {
    fill(cx.rt, rf(r), 0.0, cx.pal.separator());
}

/// A 1 px horizontal rule from `x0` to `x1` at row `y` (menu separator).
pub unsafe fn hline(cx: &Ctx, x0: i32, x1: i32, y: i32) {
    separator(cx, &Rect::new(x0, y, x1, y + 1));
}

/// The original's MultiMicrophoneToggleButton: 56x32, corner radius 3, no
/// border or fill at rest, the mic glyph and an 8 px ChevronDownSmall 8 px
/// apart, centred. It has no Style, so the default Button's states apply:
/// ControlFillColorSecondary on hover, ControlFillColorTertiary with
/// TextFillColorSecondary text when pressed.
pub unsafe fn mic_dropdown(cx: &Ctx, r: &Rect, glyph: &str, l: Look) {
    let fr = rf(r);
    let (bg, fg) = if l.disabled {
        (0, disabled_text(cx.pal))
    } else if l.pressed {
        (cx.pal.control_fill_tertiary(), cx.pal.text_secondary())
    } else if l.hover {
        (cx.pal.control_fill_secondary(), cx.pal.text())
    } else {
        (0, cx.pal.text())
    };
    fill(cx.rt, fr, cx.pxf(3.0), bg);
    let content = cx.pxf(16.0 + 8.0 + 8.0);
    let left = (fr.left + fr.right - content) / 2.0;
    let g = D2D_RECT_F {
        left,
        top: fr.top,
        right: left + cx.pxf(16.0),
        bottom: fr.bottom,
    };
    cx.fonts
        .draw(cx.rt, Face::Icon, cx.pxf(16.0), glyph, g, fg, true);
    let c = D2D_RECT_F {
        left: g.right + cx.pxf(8.0),
        top: fr.top,
        right: g.right + cx.pxf(16.0),
        bottom: fr.bottom,
    };
    cx.fonts.draw(
        cx.rt,
        Face::Icon,
        cx.pxf(8.0),
        crate::glyphs::CHEVRON_DOWN_SMALL,
        c,
        fg,
        true,
    );
    focus(cx, r, l, 3.0);
}

/// The keyboard focus visual around `r` (flyout swatches and slider).
pub unsafe fn focus_ring(cx: &Ctx, r: &Rect, radius: f64) {
    let l = Look {
        focused: true,
        ..Default::default()
    };
    focus(cx, r, l, radius);
}

unsafe fn focus(cx: &Ctx, r: &Rect, l: Look, radius: f64) {
    if !l.focused {
        return;
    }
    let fr = rf(r);
    let o = cx.pxf(3.0);
    let outer = D2D_RECT_F {
        left: fr.left - o,
        top: fr.top - o,
        right: fr.right + o,
        bottom: fr.bottom + o,
    };
    stroke(
        cx.rt,
        outer,
        cx.pxf(radius + 3.0),
        cx.pal.focus_outer(),
        cx.pxf(2.0),
    );
    let i = cx.pxf(1.0);
    let inner = D2D_RECT_F {
        left: fr.left - i,
        top: fr.top - i,
        right: fr.right + i,
        bottom: fr.bottom + i,
    };
    stroke(
        cx.rt,
        inner,
        cx.pxf(radius + 1.0),
        cx.pal.focus_inner(),
        1.0,
    );
}

/// A drop-down menu or flyout panel background.
pub unsafe fn flyout(cx: &Ctx, r: &Rect) {
    let fr = rf(r);
    let rad = cx.pxf(8.0);
    // A soft shadow under the flyout (WinUI uses a 32 px drop shadow).
    for i in 1..=4 {
        let o = cx.pxf(i as f64);
        let s = D2D_RECT_F {
            left: fr.left - o + cx.pxf(1.0),
            top: fr.top - o + cx.pxf(4.0),
            right: fr.right + o - cx.pxf(1.0),
            bottom: fr.bottom + o + cx.pxf(4.0),
        };
        fill(cx.rt, s, rad + o, argb(0.035, 0x000000));
    }
    fill(cx.rt, fr, rad, cx.pal.flyout_bg());
    stroke(cx.rt, fr, rad, cx.pal.flyout_border(), 1.0);
}

/// One menu row: optional glyph, label, check mark.
pub unsafe fn menu_item(cx: &Ctx, r: &Rect, glyph: &str, label: &str, checked: bool, l: Look) {
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    let bg = if l.pressed {
        cx.pal.subtle_pressed()
    } else if l.hover {
        cx.pal.subtle_hover()
    } else {
        0
    };
    fill(cx.rt, fr, rad, bg);
    if checked {
        let pill = D2D_RECT_F {
            left: fr.left,
            top: fr.top + cx.pxf(10.0),
            right: fr.left + cx.pxf(3.0),
            bottom: fr.bottom - cx.pxf(10.0),
        };
        fill(cx.rt, pill, cx.pxf(1.5), cx.pal.accent_fill());
    }
    let mut x = fr.left + cx.pxf(12.0);
    if !glyph.is_empty() {
        let g = D2D_RECT_F {
            left: x,
            top: fr.top,
            right: x + cx.pxf(16.0),
            bottom: fr.bottom,
        };
        cx.fonts.draw(
            cx.rt,
            Face::Icon,
            cx.pxf(16.0),
            glyph,
            g,
            cx.pal.text(),
            true,
        );
        x += cx.pxf(28.0);
    }
    let t = D2D_RECT_F {
        left: x,
        top: fr.top,
        right: fr.right - cx.pxf(12.0),
        bottom: fr.bottom,
    };
    cx.fonts.draw(
        cx.rt,
        Face::Text,
        cx.pxf(14.0),
        label,
        t,
        cx.pal.text(),
        false,
    );
    focus(cx, r, l, 4.0);
}

/// A row of the mic menu (MultiMicrophoneFlyout), in WinUI 2.8's own item
/// templates rather than the app's list style: inside the 11 px padding a
/// 12 px mark, then the text. `radio`: a RadioMenuFlyoutItem (RadioBullet
/// E915, 16 px after it, TextFillColorSecondary until hovered); else a
/// ToggleMenuFlyoutItem (Checkmark E73E, 12 px after it). `marked`: checked.
pub unsafe fn mic_menu_item(cx: &Ctx, r: &Rect, radio: bool, marked: bool, label: &str, l: Look) {
    let fr = rf(r);
    let bg = if l.pressed {
        cx.pal.subtle_pressed()
    } else if l.hover {
        cx.pal.subtle_hover()
    } else {
        0
    };
    fill(cx.rt, fr, cx.pxf(4.0), bg);
    let x = fr.left + cx.pxf(11.0);
    if marked {
        let g = D2D_RECT_F {
            left: x,
            top: fr.top,
            right: x + cx.pxf(12.0),
            bottom: fr.bottom,
        };
        let (glyph, c) = if !radio {
            (crate::glyphs::CHECK, cx.pal.text())
        } else if l.hover && !l.pressed {
            (crate::glyphs::RADIO_BULLET, cx.pal.text())
        } else {
            (crate::glyphs::RADIO_BULLET, cx.pal.text_secondary())
        };
        cx.fonts
            .draw(cx.rt, Face::Icon, cx.pxf(12.0), glyph, g, c, true);
    }
    let t = D2D_RECT_F {
        left: x + cx.pxf(if radio { 28.0 } else { 24.0 }),
        top: fr.top,
        right: fr.right - cx.pxf(11.0),
        bottom: fr.bottom,
    };
    cx.fonts.draw(
        cx.rt,
        Face::Text,
        cx.pxf(14.0),
        label,
        t,
        cx.pal.text(),
        false,
    );
    focus(cx, r, l, 4.0);
}

/// A colour swatch in the pen flyout.
pub unsafe fn swatch(cx: &Ctx, r: &Rect, rgb: u32, selected: bool, hover: bool) {
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    if selected || hover {
        stroke(
            cx.rt,
            fr,
            rad,
            if selected {
                cx.pal.accent_fill()
            } else {
                cx.pal.bar_border()
            },
            cx.pxf(2.0),
        );
    }
    let i = cx.pxf(4.0);
    let inner = D2D_RECT_F {
        left: fr.left + i,
        top: fr.top + i,
        right: fr.right - i,
        bottom: fr.bottom - i,
    };
    fill(cx.rt, inner, cx.pxf(2.0), 0xFF00_0000 | rgb);
    stroke(cx.rt, inner, cx.pxf(2.0), cx.pal.bar_border(), 1.0);
}

/// A horizontal slider: track, filled part and thumb.
pub unsafe fn slider(cx: &Ctx, r: &Rect, t: f32, hover: bool) {
    let fr = rf(r);
    let mid = (fr.top + fr.bottom) / 2.0;
    let h = cx.pxf(4.0) / 2.0;
    let x = fr.left + (fr.right - fr.left) * t.clamp(0.0, 1.0);
    fill(
        cx.rt,
        D2D_RECT_F {
            left: fr.left,
            top: mid - h,
            right: fr.right,
            bottom: mid + h,
        },
        h,
        cx.pal.text_secondary() & 0x80FF_FFFF,
    );
    fill(
        cx.rt,
        D2D_RECT_F {
            left: fr.left,
            top: mid - h,
            right: x,
            bottom: mid + h,
        },
        h,
        cx.pal.accent_fill(),
    );
    let rr = cx.pxf(10.0);
    if let Some(b) = brush(cx.rt, cx.pal.flyout_bg()) {
        let e = D2D1_ELLIPSE {
            point: Vector2::new(x, mid),
            radiusX: rr,
            radiusY: rr,
        };
        cx.rt.FillEllipse(&e, &b);
        if let Some(sb) = brush(cx.rt, cx.pal.bar_border()) {
            cx.rt.DrawEllipse(&e, &sb, 1.0, None);
        }
        let ir = if hover { cx.pxf(7.0) } else { cx.pxf(6.0) };
        if let Some(ab) = brush(cx.rt, cx.pal.accent_fill()) {
            cx.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(x, mid),
                    radiusX: ir,
                    radiusY: ir,
                },
                &ab,
            );
        }
    }
}

/// Small rounded popup with text, like the size readout or a tooltip.
pub unsafe fn tooltip(cx: &Ctx, at: (f32, f32), text: &str, bounds: &D2D_RECT_F) -> D2D_RECT_F {
    let size = cx.pxf(12.0);
    let (tw, th) = cx.fonts.measure(Face::Text, size, text);
    let (px, py) = (cx.pxf(8.0), cx.pxf(5.0));
    let w = tw.ceil() + 2.0 * px;
    let h = th.ceil() + 2.0 * py;
    let x = at.0.min(bounds.right - w).max(bounds.left);
    let y = at.1.min(bounds.bottom - h).max(bounds.top);
    let r = D2D_RECT_F {
        left: x.round(),
        top: y.round(),
        right: (x + w).round(),
        bottom: (y + h).round(),
    };
    let rad = cx.pxf(4.0);
    fill(cx.rt, r, rad, cx.pal.flyout_bg());
    stroke(cx.rt, r, rad, cx.pal.tooltip_border(), 1.0);
    let t = D2D_RECT_F {
        left: r.left + px,
        top: r.top,
        right: r.right - px + 1.0,
        bottom: r.bottom,
    };
    cx.fonts
        .draw(cx.rt, Face::Text, size, text, t, cx.pal.text(), false);
    r
}

/// Selection border: white, 2 DIP, dashed 2 / 1.5 (multiples of the width,
/// like XAML's StrokeDashArray).
pub unsafe fn selection_border(cx: &Ctx, r: &Rect, dashed: bool) {
    let Ok(factory) = cx.rt.GetFactory() else {
        return;
    };
    let t = cx.pxf(2.0).max(1.0);
    let fr = rf(r);
    let h = t / 2.0;
    let inner = D2D_RECT_F {
        left: fr.left + h,
        top: fr.top + h,
        right: fr.right - h,
        bottom: fr.bottom - h,
    };
    let Some(b) = brush(cx.rt, 0xFFFF_FFFF) else {
        return;
    };
    if dashed {
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            dashStyle: D2D1_DASH_STYLE_CUSTOM,
            ..Default::default()
        };
        if let Ok(ss) = factory.CreateStrokeStyle(&props, Some(&[2.0, 1.5])) {
            cx.rt.DrawRectangle(&inner, &b, t, &ss);
            return;
        }
    }
    cx.rt.DrawRectangle(&inner, &b, t, None);
}

/// Editable selection handles: L-shaped corners and pills on the edges,
/// white with a thin dark border.
pub unsafe fn handles(cx: &Ctx, r: &Rect) {
    let Ok(factory) = cx.rt.GetFactory() else {
        return;
    };
    let fr = rf(r);
    let t = cx.pxf(6.0);
    let arm = cx.pxf(16.0);
    let (Some(fillb), Some(edge)) = (
        brush(cx.rt, 0xFFFF_FFFF),
        brush(cx.rt, cx.pal.handle_border()),
    ) else {
        return;
    };
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        ..Default::default()
    };
    let Ok(round) = factory.CreateStrokeStyle(&props, None) else {
        return;
    };
    // Corners: an L whose arms run along the two edges.
    let (l, tp, rr, b) = (fr.left, fr.top, fr.right, fr.bottom);
    let arm_x = arm.min((rr - l) / 2.0);
    let arm_y = arm.min((b - tp) / 2.0);
    let corners = [
        ((l, tp), (1.0, 1.0)),
        ((rr, tp), (-1.0, 1.0)),
        ((l, b), (1.0, -1.0)),
        ((rr, b), (-1.0, -1.0)),
    ];
    for ((x, y), (dx, dy)) in corners {
        let Ok(path) = factory.CreatePathGeometry() else {
            continue;
        };
        let Ok(sink) = path.Open() else { continue };
        sink.BeginFigure(Vector2::new(x + dx * arm_x, y), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddLine(Vector2::new(x, y));
        sink.AddLine(Vector2::new(x, y + dy * arm_y));
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        let _ = sink.Close();
        cx.rt.DrawGeometry(&path, &edge, t + 2.0, &round);
        cx.rt.DrawGeometry(&path, &fillb, t, &round);
    }
    // Edge pills, 32 x 6, if the edge is long enough.
    let pill = cx.pxf(32.0);
    let (mx, my) = ((l + rr) / 2.0, (tp + b) / 2.0);
    let mut pills = Vec::new();
    if rr - l > 2.0 * arm + pill {
        pills.push(((mx - pill / 2.0, tp), (mx + pill / 2.0, tp)));
        pills.push(((mx - pill / 2.0, b), (mx + pill / 2.0, b)));
    }
    if b - tp > 2.0 * arm + pill {
        pills.push(((l, my - pill / 2.0), (l, my + pill / 2.0)));
        pills.push(((rr, my - pill / 2.0), (rr, my + pill / 2.0)));
    }
    for ((x0, y0), (x1, y1)) in pills {
        cx.rt.DrawLine(
            Vector2::new(x0, y0),
            Vector2::new(x1, y1),
            &edge,
            t + 2.0,
            &round,
        );
        cx.rt.DrawLine(
            Vector2::new(x0, y0),
            Vector2::new(x1, y1),
            &fillb,
            t,
            &round,
        );
    }
}

/// Padding between a text box's edge and its text, px.
pub fn text_pad(style: &ink::TextStyle) -> f32 {
    (style.size * 0.25).round().max(2.0)
}

/// Unwrapped layout of `text` in `style`, its lines aligned within the
/// widest one. Returns the layout and the text's width and height in px.
pub fn text_layout(
    dw: &IDWriteFactory,
    text: &str,
    style: &ink::TextStyle,
) -> Option<(IDWriteTextLayout, f32, f32)> {
    unsafe {
        let f = dw
            .CreateTextFormat(
                &HSTRING::from(style.family),
                None,
                if style.bold {
                    DWRITE_FONT_WEIGHT_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                if style.italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                },
                DWRITE_FONT_STRETCH_NORMAL,
                style.size.max(1.0),
                w!(""),
            )
            .ok()?;
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = f.SetTextAlignment(match style.align {
            ink::Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            ink::Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            ink::Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        });
        let t: Vec<u16> = text.encode_utf16().collect();
        let l = dw.CreateTextLayout(&t, &f, 100_000.0, 100_000.0).ok()?;
        if style.underline && !t.is_empty() {
            let _ = l.SetUnderline(
                true,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: t.len() as u32,
                },
            );
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        l.GetMetrics(&mut m).ok()?;
        let w = m.widthIncludingTrailingWhitespace.max(1.0);
        let _ = l.SetMaxWidth(w);
        let _ = l.SetMaxHeight(m.height);
        Some((l, w, m.height))
    }
}

/// Size of a text box holding `text`, padding included, px.
pub fn text_extent(dw: &IDWriteFactory, text: &str, style: &ink::TextStyle) -> (f32, f32) {
    let pad = text_pad(style);
    match text_layout(dw, text, style) {
        Some((_, w, h)) => (w + 2.0 * pad, h + 2.0 * pad),
        None => (2.0 * pad, 2.0 * pad),
    }
}

/// UTF-16 position in `text` nearest to `p`, relative to the box's corner.
pub fn text_hit(dw: &IDWriteFactory, text: &str, style: &ink::TextStyle, p: (f32, f32)) -> u32 {
    let pad = text_pad(style);
    let Some((l, _, _)) = text_layout(dw, text, style) else {
        return 0;
    };
    let mut trailing = windows::core::BOOL(0);
    let mut inside = windows::core::BOOL(0);
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        if l.HitTestPoint(p.0 - pad, p.1 - pad, &mut trailing, &mut inside, &mut m)
            .is_err()
        {
            return 0;
        }
    }
    m.textPosition + if trailing.as_bool() { m.length } else { 0 }
}

/// The text box being edited at `at` (client px): a frame, the placeholder
/// when empty, and the caret at UTF-16 position `caret`.
#[allow(clippy::too_many_arguments)]
pub unsafe fn text_edit(
    cx: &Ctx,
    at: Vector2,
    ext: (f32, f32),
    text: &str,
    style: &ink::TextStyle,
    caret: u32,
    placeholder: &str,
    caret_on: bool,
) {
    let rt = cx.rt;
    let pad = text_pad(style);
    let r = D2D_RECT_F {
        left: at.x,
        top: at.y,
        right: at.x + ext.0,
        bottom: at.y + ext.1,
    };
    let o = D2D_RECT_F {
        left: r.left - 1.0,
        top: r.top - 1.0,
        right: r.right + 1.0,
        bottom: r.bottom + 1.0,
    };
    stroke(rt, o, 0.0, 0x6600_0000, 1.0);
    stroke(rt, r, 0.0, 0xFFFF_FFFF, 1.0);
    if text.is_empty() {
        if let (Some((l, _, _)), Some(b)) = (
            text_layout(&cx.fonts.dw, placeholder, style),
            brush(rt, 0x9980_8080),
        ) {
            rt.DrawTextLayout(
                Vector2::new(at.x + pad, at.y + pad),
                &l,
                &b,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }
    if !caret_on {
        return;
    }
    let Some((l, _, h)) = text_layout(&cx.fonts.dw, text, style) else {
        return;
    };
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let mut m = DWRITE_HIT_TEST_METRICS::default();
    let height = if l
        .HitTestTextPosition(caret, false, &mut x, &mut y, &mut m)
        .is_ok()
    {
        m.height
    } else {
        h
    };
    if text.is_empty() {
        x = 0.0;
    }
    if let Some(b) = brush(rt, style.color | 0xFF00_0000) {
        let cxx = (at.x + pad + x).round() + 0.5;
        rt.DrawLine(
            Vector2::new(cxx, at.y + pad + y),
            Vector2::new(cxx, at.y + pad + y + height),
            &b,
            (style.size / 16.0).clamp(1.0, 3.0),
            None,
        );
    }
}

/// A drop-down with a glyph and a colour bar under it (text colour and
/// text highlight). `rgb` None draws an empty, outlined bar.
pub unsafe fn color_dropdown(cx: &Ctx, r: &Rect, glyph: &str, rgb: Option<u32>, l: Look) {
    let mut g = *r;
    g.bottom -= to_px(3.0, cx.dpi);
    dropdown(
        cx,
        &g,
        glyph,
        "",
        Look {
            focused: false,
            ..l
        },
    );
    let fr = rf(r);
    let left = fr.left + cx.pxf(12.0);
    let bar = D2D_RECT_F {
        left,
        top: fr.bottom - cx.pxf(8.0),
        right: left + cx.pxf(16.0),
        bottom: fr.bottom - cx.pxf(5.0),
    };
    match rgb {
        Some(c) => {
            fill(cx.rt, bar, cx.pxf(1.0), 0xFF00_0000 | c);
            if c == 0xFFFFFF {
                stroke(cx.rt, bar, cx.pxf(1.0), cx.pal.bar_border(), 1.0);
            }
        }
        None => stroke(cx.rt, bar, cx.pxf(1.0), cx.pal.text_secondary(), 1.0),
    }
    focus(cx, r, l, 4.0);
}

/// Draws strokes, offset by `-origin` (virtual to client pixels).
pub unsafe fn ink(
    rt: &ID2D1RenderTarget,
    dw: &IDWriteFactory,
    strokes: &[&Stroke],
    origin: (f32, f32),
) {
    let Ok(factory) = rt.GetFactory() else { return };
    let round_props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        ..Default::default()
    };
    let Ok(round) = factory.CreateStrokeStyle(&round_props, None) else {
        return;
    };
    let flat_props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_SQUARE,
        endCap: D2D1_CAP_STYLE_SQUARE,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        ..Default::default()
    };
    let Ok(flat) = factory.CreateStrokeStyle(&flat_props, None) else {
        return;
    };
    let p = |q: (f32, f32)| Vector2::new(q.0 - origin.0, q.1 - origin.1);
    for s in strokes {
        match s {
            Stroke::Text {
                at,
                text,
                style,
                ext,
            } => {
                let o = p(*at);
                if style.bg != 0 {
                    let r = D2D_RECT_F {
                        left: o.x,
                        top: o.y,
                        right: o.x + ext.0,
                        bottom: o.y + ext.1,
                    };
                    fill(rt, r, 0.0, style.bg);
                }
                if let (Some((l, _, _)), Some(b)) =
                    (text_layout(dw, text, style), brush(rt, style.color))
                {
                    let pad = text_pad(style);
                    rt.DrawTextLayout(
                        Vector2::new(o.x + pad, o.y + pad),
                        &l,
                        &b,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
            Stroke::Free {
                pts,
                color,
                width,
                highlighter,
            } => {
                let Some(b) = brush(rt, *color) else { continue };
                let style = if *highlighter { &flat } else { &round };
                if pts.len() == 1 {
                    let r = width / 2.0;
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: p(pts[0]),
                            radiusX: r,
                            radiusY: r,
                        },
                        &b,
                    );
                    continue;
                }
                let Ok(path) = factory.CreatePathGeometry() else {
                    continue;
                };
                let Ok(sink) = path.Open() else { continue };
                sink.BeginFigure(p(pts[0]), D2D1_FIGURE_BEGIN_HOLLOW);
                // Quadratic curves through the midpoints smooth the polyline.
                for i in 1..pts.len() - 1 {
                    let m = (
                        (pts[i].0 + pts[i + 1].0) / 2.0,
                        (pts[i].1 + pts[i + 1].1) / 2.0,
                    );
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: p(pts[i]),
                        point2: p(m),
                    });
                }
                sink.AddLine(p(pts[pts.len() - 1]));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                rt.DrawGeometry(&path, &b, *width, style);
            }
            Stroke::Shape {
                kind,
                a,
                b: bb,
                color,
                width,
            } => {
                let Some(br) = brush(rt, *color) else {
                    continue;
                };
                let (pa, pb) = (p(*a), p(*bb));
                let r = D2D_RECT_F {
                    left: pa.x.min(pb.x),
                    top: pa.y.min(pb.y),
                    right: pa.x.max(pb.x),
                    bottom: pa.y.max(pb.y),
                };
                match kind {
                    ShapeKind::Square => rt.DrawRectangle(&r, &br, *width, &round),
                    ShapeKind::Oval => rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0),
                            radiusX: (r.right - r.left) / 2.0,
                            radiusY: (r.bottom - r.top) / 2.0,
                        },
                        &br,
                        *width,
                        &round,
                    ),
                    ShapeKind::Line => rt.DrawLine(pa, pb, &br, *width, &round),
                    ShapeKind::Arrow => {
                        rt.DrawLine(pa, pb, &br, *width, &round);
                        for (h0, h1) in ink::arrow_head(*a, *bb, (width * 4.0).max(12.0)) {
                            rt.DrawLine(p(h0), p(h1), &br, *width, &round);
                        }
                    }
                }
            }
        }
    }
}

/// Look of a bar item from the overlay's pointer and focus state.
pub fn look(id: Id, hover: Option<Id>, pressed: Option<Id>, focused: Option<Id>) -> Look {
    Look {
        hover: hover == Some(id),
        pressed: pressed == Some(id) && hover == Some(id),
        focused: focused == Some(id),
        ..Default::default()
    }
}

/// Subtle button with an icon and a label (text extractor's "Copy all
/// text").
pub unsafe fn icon_text_button(cx: &Ctx, r: &Rect, glyph: &str, label: &str, l: Look) {
    let fr = rf(r);
    let rad = cx.pxf(4.0);
    let (bg, fg) = if l.disabled {
        (0, disabled_text(cx.pal))
    } else if l.pressed {
        (cx.pal.subtle_pressed(), cx.pal.subtle_pressed_text())
    } else if l.hover {
        (cx.pal.subtle_hover(), cx.pal.subtle_hover_text())
    } else {
        (0, cx.pal.text())
    };
    fill(cx.rt, fr, rad, bg);
    let x = fr.left + cx.pxf(12.0);
    let g = D2D_RECT_F {
        left: x,
        top: fr.top,
        right: x + cx.pxf(16.0),
        bottom: fr.bottom,
    };
    cx.fonts
        .draw(cx.rt, Face::Icon, cx.pxf(16.0), glyph, g, fg, true);
    let t = D2D_RECT_F {
        left: x + cx.pxf(24.0),
        top: fr.top,
        right: fr.right,
        bottom: fr.bottom,
    };
    cx.fonts
        .draw(cx.rt, Face::Text, cx.pxf(14.0), label, t, fg, false);
    focus(cx, r, l, 4.0);
}

/// AccentButtonStyle with a glyph and a label, centred (8 DIP apart).
pub unsafe fn accent_button(cx: &Ctx, r: &Rect, glyph: &str, label: &str, l: Look) {
    let fr = rf(r);
    let bg = if l.pressed {
        cx.pal.accent_fill_pressed()
    } else if l.hover {
        cx.pal.accent_fill_hover()
    } else {
        cx.pal.accent_fill()
    };
    fill(cx.rt, fr, cx.pxf(4.0), bg);
    let fg = cx.pal.text_on_accent();
    let g = cx.pxf(16.0);
    let tw = cx.fonts.measure(Face::Text, cx.pxf(14.0), label).0;
    let x = (fr.left + fr.right - (g + cx.pxf(8.0) + tw)) / 2.0;
    let gr = D2D_RECT_F {
        left: x,
        right: x + g,
        ..fr
    };
    cx.fonts.draw(cx.rt, Face::Icon, g, glyph, gr, fg, true);
    let tr = D2D_RECT_F {
        left: x + g + cx.pxf(8.0),
        right: fr.right,
        ..fr
    };
    cx.fonts
        .draw(cx.rt, Face::Text, cx.pxf(14.0), label, tr, fg, false);
    focus(cx, r, l, 4.0);
}

/// A line of 14 px text centred in `r` (the recording duration timer).
pub unsafe fn centered_text(cx: &Ctx, r: &Rect, text: &str, argb: u32) {
    cx.fonts
        .draw(cx.rt, Face::Text, cx.pxf(14.0), text, rf(r), argb, true);
}

/// InfoBar-like message centred under `below`: icon and one line of text.
pub unsafe fn toast(cx: &Ctx, below: &Rect, glyph: &str, icon_argb: u32, text: &str) {
    let size = cx.pxf(14.0);
    let (tw, _) = cx.fonts.measure(Face::Text, size, text);
    let h = cx.pxf(40.0);
    let w = cx.pxf(16.0 + 16.0 + 12.0 + 16.0) + tw.ceil();
    let x = ((below.left + below.right) as f32 / 2.0 - w / 2.0).round();
    let y = below.bottom as f32 + cx.pxf(8.0);
    let r = D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    flyout_rect(cx, r);
    let g = D2D_RECT_F {
        left: x + cx.pxf(16.0),
        top: y,
        right: x + cx.pxf(32.0),
        bottom: y + h,
    };
    cx.fonts
        .draw(cx.rt, Face::Icon, cx.pxf(16.0), glyph, g, icon_argb, true);
    let t = D2D_RECT_F {
        left: x + cx.pxf(44.0),
        top: y,
        right: x + w,
        bottom: y + h,
    };
    cx.fonts
        .draw(cx.rt, Face::Text, size, text, t, cx.pal.text(), false);
}

unsafe fn flyout_rect(cx: &Ctx, fr: D2D_RECT_F) {
    let rad = cx.pxf(8.0);
    fill(cx.rt, fr, rad, cx.pal.infobar_bg());
    stroke(cx.rt, fr, rad, cx.pal.flyout_border(), 1.0);
}

/// Colour picker magnifier: `cells` x `cells` frame pixels around the
/// pointer `at` (client px), zoomed into a 92 DIP rounded square, with the
/// centre pixel outlined; under it the inspector with a 32 DIP swatch and
/// the colour text. Placed down-right of the pointer, flipped at edges.
pub unsafe fn magnifier(
    cx: &Ctx,
    bmp: &ID2D1Bitmap,
    at: (i32, i32),
    full: &Rect,
    rgb: u32,
    text: &str,
) {
    let rt = cx.rt;
    let Ok(factory) = rt.GetFactory() else { return };
    let cells = 11i32;
    let size = cx.pxf(92.0);
    let gap = cx.pxf(20.0);
    let insp_h = cx.pxf(48.0);
    let (tw, _) = cx.fonts.measure(Face::Semibold, cx.pxf(14.0), text);
    let insp_w = (cx.pxf(8.0 + 32.0 + 12.0 + 12.0) + tw.ceil()).max(size);
    let total_w = insp_w.max(size);
    let total_h = size + cx.pxf(4.0) + insp_h;
    let mut x = at.0 as f32 + gap;
    let mut y = at.1 as f32 + gap;
    if x + total_w > full.right as f32 {
        x = at.0 as f32 - gap - total_w;
    }
    if y + total_h > full.bottom as f32 {
        y = at.1 as f32 - gap - total_h;
    }
    let mx = (x + (total_w - size) / 2.0).round();
    let my = y.round();
    let dst = D2D_RECT_F {
        left: mx,
        top: my,
        right: mx + size,
        bottom: my + size,
    };
    let half = cells / 2;
    let src = D2D_RECT_F {
        left: (at.0 - half) as f32,
        top: (at.1 - half) as f32,
        right: (at.0 + half + 1) as f32,
        bottom: (at.1 + half + 1) as f32,
    };
    let rad = cx.pxf(8.0);
    fill(rt, dst, rad, 0xFF00_0000);
    if let Ok(geo) = factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
        rect: dst,
        radiusX: rad,
        radiusY: rad,
    }) {
        if let Ok(layer) = rt.CreateLayer(None) {
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: dst,
                geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                ..Default::default()
            };
            rt.PushLayer(&params, &layer);
            rt.DrawBitmap(
                bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                Some(&src),
            );
            rt.PopLayer();
            let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
        }
    }
    let cell = size / cells as f32;
    let c = D2D_RECT_F {
        left: dst.left + cell * half as f32,
        top: dst.top + cell * half as f32,
        right: dst.left + cell * (half + 1) as f32,
        bottom: dst.top + cell * (half + 1) as f32,
    };
    stroke(rt, c, 0.0, 0xFF00_0000, 1.0);
    stroke(
        rt,
        D2D_RECT_F {
            left: c.left - 1.0,
            top: c.top - 1.0,
            right: c.right + 1.0,
            bottom: c.bottom + 1.0,
        },
        0.0,
        0xFFFF_FFFF,
        1.0,
    );
    stroke(rt, dst, rad, 0xFFFF_FFFF, cx.pxf(2.0));
    let o = D2D_RECT_F {
        left: dst.left - 1.0,
        top: dst.top - 1.0,
        right: dst.right + 1.0,
        bottom: dst.bottom + 1.0,
    };
    stroke(rt, o, rad + 1.0, 0x6600_0000, 1.0);
    // Inspector.
    let ix = (x + (total_w - insp_w) / 2.0).round();
    let iy = (dst.bottom + cx.pxf(4.0)).round();
    let ir = D2D_RECT_F {
        left: ix,
        top: iy,
        right: ix + insp_w,
        bottom: iy + insp_h,
    };
    fill(rt, ir, rad, cx.pal.flyout_bg());
    stroke(rt, ir, rad, cx.pal.flyout_border(), 1.0);
    let s = D2D_RECT_F {
        left: ix + cx.pxf(8.0),
        top: iy + cx.pxf(8.0),
        right: ix + cx.pxf(40.0),
        bottom: iy + cx.pxf(40.0),
    };
    fill(rt, s, cx.pxf(4.0), 0xFF00_0000 | rgb);
    stroke(rt, s, cx.pxf(4.0), cx.pal.bar_border(), 1.0);
    let t = D2D_RECT_F {
        left: ix + cx.pxf(52.0),
        top: iy,
        right: ir.right,
        bottom: ir.bottom,
    };
    cx.fonts.draw(
        rt,
        Face::Semibold,
        cx.pxf(14.0),
        text,
        t,
        cx.pal.text(),
        false,
    );
}

/// Height of `s` wrapped at `width` px.
pub fn wrapped_height(fonts: &Fonts, face: Face, px: f32, s: &str, width: f32) -> f32 {
    let Some(f) = fonts.get(face, px, false) else {
        return 0.0;
    };
    let t: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        let Ok(l) = fonts.dw.CreateTextLayout(&t, &f, width, 10000.0) else {
            return 0.0;
        };
        let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = l.GetMetrics(&mut m);
        m.height
    }
}

/// 14 DIP text wrapped at `width`, top-left at `at`, in the text colour.
unsafe fn draw_wrapped(cx: &Ctx, face: Face, s: &str, at: Vector2, width: f32) {
    let (Some(f), Some(b)) = (
        cx.fonts.get(face, cx.pxf(14.0), false),
        brush(cx.rt, cx.pal.text()),
    ) else {
        return;
    };
    let t: Vec<u16> = s.encode_utf16().collect();
    let Ok(l) = cx.fonts.dw.CreateTextLayout(&t, &f, width, 10000.0) else {
        return;
    };
    let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    cx.rt
        .DrawTextLayout(at, &l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
}

/// Layout of a teaching tip: the box, and the close button inside it.
pub struct TipLayout {
    pub rect: Rect,
    pub button: Rect,
    /// x of the tail's tip, which points up at the target.
    pub tail_x: i32,
}

pub const TIP_W: f64 = 320.0;
const TIP_PAD: f64 = 12.0;
const TIP_TAIL: f64 = 8.0;

/// Teaching tip below `target` (PreferredPlacement Bottom), kept inside
/// `full`. Width 320 DIP, padding 12, title, subtitle, full-width button.
pub fn tip_layout(
    fonts: &Fonts,
    dpi: u32,
    target: &Rect,
    full: &Rect,
    title: &str,
    subtitle: &str,
) -> TipLayout {
    let px = |d: f64| to_px(d, dpi);
    let w = px(TIP_W);
    let inner = (w - 2 * px(TIP_PAD)) as f32;
    let size = (14.0 * dpi as f64 / 96.0) as f32;
    let th = wrapped_height(fonts, Face::Semibold, size, title, inner).ceil() as i32;
    let sh = wrapped_height(fonts, Face::Text, size, subtitle, inner).ceil() as i32;
    let h = px(TIP_PAD) + th + px(4.0) + sh + px(TIP_PAD) + px(32.0) + px(TIP_PAD);
    let tail_x = (target.left + target.right) / 2;
    let x = (tail_x - w / 2).clamp(
        full.left + px(8.0),
        (full.right - px(8.0) - w).max(full.left),
    );
    let y = target.bottom + px(4.0) + px(TIP_TAIL);
    let rect = Rect::xywh(x, y, w, h);
    let button = Rect::xywh(
        x + px(TIP_PAD),
        y + h - px(TIP_PAD) - px(32.0),
        w - 2 * px(TIP_PAD),
        px(32.0),
    );
    TipLayout {
        rect,
        button,
        tail_x,
    }
}

pub unsafe fn teaching_tip(
    cx: &Ctx,
    l: &TipLayout,
    title: &str,
    subtitle: &str,
    button: &str,
    b: Look,
) {
    let rt = cx.rt;
    let fr = rf(&l.rect);
    flyout(cx, &l.rect);
    // Tail: a small triangle pointing up at the target.
    if let Ok(factory) = rt.GetFactory() {
        if let (Ok(path), Some(bg), Some(edge)) = (
            factory.CreatePathGeometry(),
            brush(rt, cx.pal.flyout_bg()),
            brush(rt, cx.pal.flyout_border()),
        ) {
            if let Ok(sink) = path.Open() {
                let t = cx.pxf(TIP_TAIL);
                let x = l.tail_x as f32;
                sink.BeginFigure(Vector2::new(x - t, fr.top + 0.5), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(Vector2::new(x, fr.top - t));
                sink.AddLine(Vector2::new(x + t, fr.top + 0.5));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                rt.FillGeometry(&path, &bg, None);
                rt.DrawGeometry(&path, &edge, 1.0, None);
                // Hide the box border under the tail's base.
                fill(
                    rt,
                    D2D_RECT_F {
                        left: x - t + 1.0,
                        top: fr.top,
                        right: x + t - 1.0,
                        bottom: fr.top + 1.5,
                    },
                    0.0,
                    cx.pal.flyout_bg(),
                );
            }
        }
    }
    let pad = cx.pxf(TIP_PAD);
    let inner = fr.right - fr.left - 2.0 * pad;
    let size = cx.pxf(14.0);
    draw_wrapped(
        cx,
        Face::Semibold,
        title,
        Vector2::new(fr.left + pad, fr.top + pad),
        inner,
    );
    let th = wrapped_height(cx.fonts, Face::Semibold, size, title, inner).ceil();
    let y = fr.top + pad + th + cx.pxf(4.0);
    draw_wrapped(
        cx,
        Face::Text,
        subtitle,
        Vector2::new(fr.left + pad, y),
        inner,
    );
    // Standard button: ControlFillColorDefault / Secondary / Tertiary. TUNE
    let br = rf(&l.button);
    let fillc = match (cx.pal.dark, b.pressed, b.hover) {
        (true, true, _) => 0x08FF_FFFF,
        (true, false, true) => 0x15FF_FFFF,
        (true, false, false) => 0x0FFF_FFFF,
        (false, true, _) => 0x4DF9_F9F9,
        (false, false, true) => 0x80F9_F9F9,
        (false, false, false) => 0xB3FF_FFFF,
    };
    fill(rt, br, cx.pxf(4.0), fillc);
    stroke(
        rt,
        br,
        cx.pxf(4.0),
        if cx.pal.dark { 0x18FF_FFFF } else { 0x29000000 },
        1.0,
    );
    cx.fonts
        .draw(rt, Face::Text, size, button, br, cx.pal.text(), true);
    focus(cx, &l.button, b, 4.0);
}

/// True if the system font collection has `family`.
pub fn family_installed(dw: &IDWriteFactory, family: &str) -> bool {
    unsafe {
        let mut c: Option<IDWriteFontCollection> = None;
        if dw.GetSystemFontCollection(&mut c, false).is_err() {
            return true;
        }
        let Some(c) = c else { return true };
        let mut i = 0u32;
        let mut found = windows::core::BOOL(0);
        c.FindFamilyName(&HSTRING::from(family), &mut i, &mut found)
            .is_ok()
            && found.as_bool()
    }
}

/// A button's tooltip (ToolTipService.Placement Bottom): centred under
/// `item`, 12 DIP below it, or above when it does not fit below.
pub unsafe fn tooltip_below(cx: &Ctx, item: &Rect, text: &str, bounds: &D2D_RECT_F) {
    let size = cx.pxf(12.0);
    let (tw, th) = cx.fonts.measure(Face::Text, size, text);
    let w = tw.ceil() + 2.0 * cx.pxf(8.0);
    let h = th.ceil() + 2.0 * cx.pxf(5.0);
    let gap = cx.pxf(12.0);
    let x = (item.left + item.right) as f32 / 2.0 - w / 2.0;
    let mut y = item.bottom as f32 + gap;
    if y + h > bounds.bottom {
        y = item.top as f32 - gap - h;
    }
    tooltip(cx, (x, y), text, bounds);
}

/// Keyboard pointer: a 1 px white cross with a dark outline, 24 DIP wide,
/// where the arrow keys put it (the system cursor is not moved).
pub unsafe fn crosshair(cx: &Ctx, at: (f32, f32)) {
    let h = cx.pxf(12.0);
    let (x, y) = (at.0.round() + 0.5, at.1.round() + 0.5);
    for (argb, w) in [(0xB300_0000u32, 3.0f32), (0xFFFF_FFFF, 1.0)] {
        if let Some(b) = brush(cx.rt, argb) {
            cx.rt
                .DrawLine(Vector2::new(x - h, y), Vector2::new(x + h, y), &b, w, None);
            cx.rt
                .DrawLine(Vector2::new(x, y - h), Vector2::new(x, y + h), &b, w, None);
        }
    }
}
