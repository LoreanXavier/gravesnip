//! Direct2D drawing for the editor.
//!
//! The document (image plus annotations) is composed into an offscreen
//! bitmap at image resolution. The screen shows that bitmap scaled into a
//! swap chain owned by a XAML SwapChainPanel, with adorners on top; export
//! copies the cropped part of the same bitmap, so what is saved is exactly
//! what is shown.

use crate::capture::Frame;
use gravesnip_core::edit::doc::{Align, Doc, Item, TextBox};
use gravesnip_core::edit::ink::{Stroke, Tip};
pub use gravesnip_core::edit::ruler::Ruler;
use gravesnip_core::edit::shape::{self, Frame as BoxFrame, Kind, Shape};
use gravesnip_core::edit::view::View;
use gravesnip_core::edit::{Pt, RectF, Rgba};
use std::cell::RefCell;
use std::rc::Rc;
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_numerics::{Matrix3x2, Vector2};

pub type Result<T> = windows::core::Result<T>;

/// Shared device objects for the UI thread.
pub struct Gfx {
    pub d3d: ID3D11Device,
    pub factory: ID2D1Factory1,
    pub device: ID2D1Device,
    pub dwrite: IDWriteFactory,
}

thread_local! {
    static GFX: RefCell<Option<Rc<Gfx>>> = const { RefCell::new(None) };
}

fn create_d3d() -> Result<ID3D11Device> {
    unsafe {
        let mut d3d = None;
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let levels = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        let hw = D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            None,
        );
        if hw.is_err() || d3d.is_none() {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
        }
        d3d.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
    }
}

/// The device objects, created on first use (per thread).
pub fn gfx() -> Result<Rc<Gfx>> {
    if let Some(g) = GFX.with(|g| g.borrow().clone()) {
        return Ok(g);
    }
    let d3d = create_d3d()?;
    let factory: ID2D1Factory1 =
        unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let dxgi: IDXGIDevice = d3d.cast()?;
    let device = unsafe { factory.CreateDevice(&dxgi)? };
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let g = Rc::new(Gfx {
        d3d,
        factory,
        device,
        dwrite,
    });
    GFX.with(|c| *c.borrow_mut() = Some(g.clone()));
    Ok(g)
}

pub fn color(c: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a: c.a as f32 / 255.0,
    }
}

fn v(p: Pt) -> Vector2 {
    Vector2 { x: p.x, y: p.y }
}

fn rf(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

fn bitmap_props(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        colorContext: core::mem::ManuallyDrop::new(None),
    }
}

/// BGRA with straight alpha (WIC, capture) to premultiplied.
fn premultiply(f: &Frame) -> Vec<u8> {
    let mut out = Vec::with_capacity((f.width * f.height * 4) as usize);
    for y in 0..f.height as usize {
        let row = &f.bgra[y * f.stride as usize..y * f.stride as usize + f.width as usize * 4];
        for px in row.as_chunks::<4>().0 {
            let a = px[3] as u32;
            if a == 255 {
                out.extend_from_slice(px);
            } else {
                out.extend_from_slice(&[
                    (px[0] as u32 * a / 255) as u8,
                    (px[1] as u32 * a / 255) as u8,
                    (px[2] as u32 * a / 255) as u8,
                    a as u8,
                ]);
            }
        }
    }
    out
}

fn unpremultiply(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// Things drawn over the document on screen only.
#[derive(Default, Clone)]
pub struct Overlay {
    /// Selected shape or text box: its frame, whether it is a line, and
    /// whether to show resize handles.
    pub selection: Option<(BoxFrame, bool)>,
    /// Crop mode: the crop rectangle (image space). The rest of the image
    /// is dimmed.
    pub crop: Option<RectF>,
    /// OCR word boxes shown in text actions mode.
    pub words: Vec<RectF>,
    /// Eraser position (image space) and radius.
    pub eraser: Option<(Pt, f32)>,
    pub ruler: Option<Ruler>,
    pub dark: bool,
}

struct Swap {
    chain: IDXGISwapChain1,
    target: Option<ID2D1Bitmap1>,
    w: u32,
    h: u32,
}

/// One editor's drawing state.
pub struct Surface {
    gfx: Rc<Gfx>,
    dc: ID2D1DeviceContext,
    image: ID2D1Bitmap1,
    pub width: u32,
    pub height: u32,
    composed: ID2D1Bitmap1,
    scratch: Option<ID2D1Bitmap1>,
    /// Image space to target transform for items (identity when
    /// composing, the view transform for the live item).
    base: Matrix3x2,
    presenting: bool,
    swap: Option<Swap>,
    round: ID2D1StrokeStyle,
    square: ID2D1StrokeStyle,
    dash: ID2D1StrokeStyle,
}

impl Surface {
    pub fn new(frame: &Frame) -> Result<Surface> {
        let gfx = gfx()?;
        let dc = unsafe {
            gfx.device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
        };
        unsafe { dc.SetUnitMode(D2D1_UNIT_MODE_PIXELS) };
        let size = D2D_SIZE_U {
            width: frame.width.max(1),
            height: frame.height.max(1),
        };
        let max = unsafe { dc.GetMaximumBitmapSize() };
        if size.width > max || size.height > max {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_INVALIDARG,
            ));
        }
        let px = premultiply(frame);
        let image = unsafe {
            dc.CreateBitmap(
                size,
                Some(px.as_ptr() as _),
                frame.width * 4,
                &bitmap_props(D2D1_BITMAP_OPTIONS_NONE),
            )?
        };
        let composed =
            unsafe { dc.CreateBitmap(size, None, 0, &bitmap_props(D2D1_BITMAP_OPTIONS_TARGET))? };
        let base: &ID2D1Factory = &gfx.factory;
        let style = |cap: D2D1_CAP_STYLE, dashes: Option<&[f32]>| unsafe {
            base.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: cap,
                    endCap: cap,
                    dashCap: cap,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: if dashes.is_some() {
                        D2D1_DASH_STYLE_CUSTOM
                    } else {
                        D2D1_DASH_STYLE_SOLID
                    },
                    dashOffset: 0.0,
                },
                dashes,
            )
        };
        let round = style(D2D1_CAP_STYLE_ROUND, None)?;
        let square = style(D2D1_CAP_STYLE_SQUARE, None)?;
        let dash = style(D2D1_CAP_STYLE_FLAT, Some(&[3.0, 3.0]))?;
        Ok(Surface {
            gfx,
            dc,
            image,
            width: size.width,
            height: size.height,
            composed,
            scratch: None,
            base: Matrix3x2::identity(),
            presenting: false,
            swap: None,
            round,
            square,
            dash,
        })
    }

    fn factory(&self) -> &ID2D1Factory {
        &self.gfx.factory
    }

    fn brush(&self, c: Rgba) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&color(c), None) }
    }

    /// Redraws the document into the composed bitmap. `skip` hides one item
    /// (the one being edited or moved, drawn live by `present`).
    pub fn compose(&mut self, doc: &Doc, skip: Option<usize>) -> Result<()> {
        unsafe {
            self.dc.SetTarget(&self.composed);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(Rgba::TRANSPARENT)));
            self.dc.DrawBitmap(
                &self.image,
                None,
                1.0,
                D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
                None,
            );
        }
        let mut r = Ok(());
        for (i, it) in doc.items.iter().enumerate() {
            if Some(i) == skip {
                continue;
            }
            r = r.and(self.draw_item(it));
        }
        let end = unsafe { self.dc.EndDraw(None, None) };
        unsafe { self.dc.SetTarget(None::<&ID2D1Image>) };
        r.and(end)
    }

    fn draw_item(&mut self, it: &Item) -> Result<()> {
        unsafe { self.dc.SetTransform(&self.base) };
        match it {
            Item::Stroke(s) => self.draw_stroke(s),
            Item::Shape(s) => self.draw_shape(s),
            Item::Text(t) => self.draw_text(t),
            Item::Redaction(r) => unsafe {
                let b = self.brush(Rgba::BLACK)?;
                self.dc.FillRectangle(&rf(r.rect), &b);
                Ok(())
            },
        }
    }

    fn path(&self, pts: &[Pt]) -> Result<ID2D1PathGeometry> {
        unsafe {
            let g = self.factory().CreatePathGeometry()?;
            let sink = g.Open()?;
            sink.BeginFigure(v(pts[0]), D2D1_FIGURE_BEGIN_HOLLOW);
            let rest: Vec<Vector2> = pts[1..].iter().map(|p| v(*p)).collect();
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            Ok(g)
        }
    }

    fn draw_stroke(&mut self, s: &Stroke) -> Result<()> {
        let pts = s.smoothed();
        if pts.is_empty() {
            return Ok(());
        }
        // A tap draws a dot.
        let pts = if pts.len() == 1 {
            vec![pts[0], pts[0].add(Pt::new(0.01, 0.0))]
        } else {
            pts
        };
        let geom = self.path(&pts)?;
        match s.tip {
            Tip::Pen => unsafe {
                let b = self.brush(s.color)?;
                self.dc.DrawGeometry(&geom, &b, s.width, &self.round);
                Ok(())
            },
            Tip::Highlighter => self.draw_highlighter(&geom, s),
        }
    }

    /// Highlighter: each pixel under the stroke becomes the darker of the
    /// highlighter colour and what is there (a Darken blend of a snapshot
    /// of the composed bitmap), so text stays readable and strokes of one
    /// colour do not build up.
    fn draw_highlighter(&mut self, geom: &ID2D1PathGeometry, s: &Stroke) -> Result<()> {
        unsafe {
            // While composing, the target can't be read: snapshot it. While
            // presenting, the composed bitmap is the background as is.
            let input: ID2D1Image = if self.presenting {
                self.composed.cast()?
            } else {
                if self.scratch.is_none() {
                    let size = D2D_SIZE_U {
                        width: self.width,
                        height: self.height,
                    };
                    self.scratch = Some(self.dc.CreateBitmap(
                        size,
                        None,
                        0,
                        &bitmap_props(D2D1_BITMAP_OPTIONS_NONE),
                    )?);
                }
                let scratch = self.scratch.as_ref().unwrap();
                self.dc.Flush(None, None)?;
                scratch.CopyFromBitmap(None, &self.composed, None)?;
                scratch.cast()?
            };
            let flood = self.dc.CreateEffect(&CLSID_D2D1Flood)?;
            let c = color(s.color.with_alpha(255));
            let fc: [f32; 4] = [c.r, c.g, c.b, 1.0];
            flood.SetValue(
                D2D1_FLOOD_PROP_COLOR.0 as u32,
                D2D1_PROPERTY_TYPE_VECTOR4,
                bytes(&fc),
            )?;
            let blend = self.dc.CreateEffect(&CLSID_D2D1Blend)?;
            blend.SetInput(0, &input, true);
            blend.SetInput(1, &flood.GetOutput()?, true);
            let mode = D2D1_BLEND_MODE_DARKEN.0 as u32;
            blend.SetValue(
                D2D1_BLEND_PROP_MODE.0 as u32,
                D2D1_PROPERTY_TYPE_ENUM,
                &mode.to_le_bytes(),
            )?;
            let out = blend.GetOutput()?;
            let props = D2D1_IMAGE_BRUSH_PROPERTIES {
                sourceRectangle: D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: self.width as f32,
                    bottom: self.height as f32,
                },
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            };
            let brush = self.dc.CreateImageBrush(&out, &props, None)?;
            // Partially transparent highlighter colours fade the effect.
            brush.SetOpacity(s.color.a as f32 / 255.0);
            self.dc.DrawGeometry(geom, &brush, s.width, &self.square);
            Ok(())
        }
    }

    fn set_rot(&self, f: &BoxFrame) {
        let c = f.center();
        unsafe {
            self.dc
                .SetTransform(&(Matrix3x2::rotation_around(f.rot, v(c)) * self.base))
        };
    }

    fn draw_shape(&mut self, s: &Shape) -> Result<()> {
        let out = self.brush(s.outline)?;
        unsafe {
            match &s.kind {
                Kind::Rectangle | Kind::Oval => {
                    self.set_rot(&s.frame);
                    let r = s.frame.rect();
                    if s.kind == Kind::Rectangle {
                        if s.fill.a > 0 {
                            self.dc.FillRectangle(&rf(r), &self.brush(s.fill)?);
                        }
                        if s.outline.a > 0 {
                            self.dc
                                .DrawRectangle(&rf(r), &out, s.width, None::<&ID2D1StrokeStyle>);
                        }
                    } else {
                        let e = D2D1_ELLIPSE {
                            point: v(r.center()),
                            radiusX: r.w / 2.0,
                            radiusY: r.h / 2.0,
                        };
                        if s.fill.a > 0 {
                            self.dc.FillEllipse(&e, &self.brush(s.fill)?);
                        }
                        if s.outline.a > 0 {
                            self.dc
                                .DrawEllipse(&e, &out, s.width, None::<&ID2D1StrokeStyle>);
                        }
                    }
                }
                Kind::Line => {
                    self.dc
                        .DrawLine(v(s.frame.a), v(s.frame.b), &out, s.width, &self.round)
                }
                Kind::Arrow => {
                    let head = shape::arrow_head(s.frame.a, s.frame.b, s.width);
                    let base = head[0].add(head[2]).scale(0.5);
                    self.dc
                        .DrawLine(v(s.frame.a), v(base), &out, s.width, &self.round);
                    let g = self.factory().CreatePathGeometry()?;
                    let sink = g.Open()?;
                    sink.BeginFigure(v(head[0]), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLines(&[v(head[1]), v(head[2])]);
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    self.dc.FillGeometry(&g, &out, None::<&ID2D1Brush>);
                    self.dc
                        .DrawGeometry(&g, &out, (s.width * 0.5).max(1.0), &self.round);
                }
                Kind::Emoji(e) => {
                    self.set_rot(&s.frame);
                    self.draw_emoji(e, s.frame.rect())?;
                }
            }
        }
        Ok(())
    }

    fn draw_emoji(&self, e: &str, r: RectF) -> Result<()> {
        unsafe {
            let size = 100.0;
            let fmt = self.gfx.dwrite.CreateTextFormat(
                w!("Segoe UI Emoji"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            let text: Vec<u16> = e.encode_utf16().collect();
            let layout = self
                .gfx
                .dwrite
                .CreateTextLayout(&text, &fmt, 1000.0, 1000.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let o = layout.GetOverhangMetrics()?;
            // Ink box of the glyph inside the layout box.
            let ink = RectF::new(
                -o.left,
                -o.top,
                m.layoutWidth + o.left + o.right,
                m.layoutHeight + o.top + o.bottom,
            );
            let (iw, ih) = (ink.w.max(1.0), ink.h.max(1.0));
            let s = (r.w / iw).min(r.h / ih);
            let ox = r.x + (r.w - iw * s) / 2.0 - ink.x * s;
            let oy = r.y + (r.h - ih * s) / 2.0 - ink.y * s;
            let mut cur = Matrix3x2::identity();
            self.dc.GetTransform(&mut cur);
            self.dc
                .SetTransform(&(Matrix3x2::scale(s, s) * Matrix3x2::translation(ox, oy) * cur));
            let b = self.brush(Rgba::BLACK)?;
            self.dc.DrawTextLayout(
                Vector2 { x: 0.0, y: 0.0 },
                &layout,
                &b,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
            self.dc.SetTransform(&cur);
        }
        Ok(())
    }

    fn draw_text(&mut self, t: &TextBox) -> Result<()> {
        let layout = text_layout(&self.gfx.dwrite, t)?;
        self.set_rot(&t.frame);
        let r = t.frame.rect();
        unsafe {
            if t.style.highlight.a > 0 {
                let mut m = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut m)?;
                let hl = RectF::new(r.x + m.left - 2.0, r.y + m.top, m.width + 4.0, m.height);
                self.dc
                    .FillRectangle(&rf(hl), &self.brush(t.style.highlight)?);
            }
            let b = self.brush(t.style.color)?;
            self.dc.DrawTextLayout(
                v(Pt::new(r.x, r.y)),
                &layout,
                &b,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        Ok(())
    }

    /// What `present` would show, drawn offscreen at `w` x `h` physical
    /// pixels over `bg` (for checks where the swap chain can't be read).
    #[allow(clippy::too_many_arguments)]
    pub fn snapshot(
        &mut self,
        view: &View,
        ov: &Overlay,
        scale: f32,
        live: Option<&Item>,
        w: u32,
        h: u32,
        bg: Rgba,
    ) -> Result<Frame> {
        let size = D2D_SIZE_U {
            width: w.max(1),
            height: h.max(1),
        };
        unsafe {
            let target =
                self.dc
                    .CreateBitmap(size, None, 0, &bitmap_props(D2D1_BITMAP_OPTIONS_TARGET))?;
            self.dc.SetTarget(&target);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(bg)));
            let r = self.draw_view(view, ov, scale, live);
            let end = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None::<&ID2D1Image>);
            r?;
            end?;
            let saved = std::mem::replace(&mut self.composed, target);
            let (sw, sh) = (self.width, self.height);
            self.width = size.width;
            self.height = size.height;
            let f = self.export(RectF::new(0.0, 0.0, size.width as f32, size.height as f32));
            self.composed = saved;
            self.width = sw;
            self.height = sh;
            f
        }
    }

    /// The cropped, composed image as a straight-alpha BGRA frame.
    pub fn export(&mut self, crop: RectF) -> Result<Frame> {
        let x0 = crop.x.round().clamp(0.0, self.width as f32 - 1.0) as u32;
        let y0 = crop.y.round().clamp(0.0, self.height as f32 - 1.0) as u32;
        let x1 = (crop.right().round() as u32).clamp(x0 + 1, self.width);
        let y1 = (crop.bottom().round() as u32).clamp(y0 + 1, self.height);
        let (w, h) = (x1 - x0, y1 - y0);
        unsafe {
            let cpu = self.dc.CreateBitmap(
                D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                None,
                0,
                &bitmap_props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
            )?;
            cpu.CopyFromBitmap(
                None,
                &self.composed,
                Some(&D2D_RECT_U {
                    left: x0,
                    top: y0,
                    right: x1,
                    bottom: y1,
                }),
            )?;
            let m = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut px = vec![0u8; (w * h * 4) as usize];
            for y in 0..h as usize {
                let src =
                    std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), w as usize * 4);
                px[y * w as usize * 4..(y + 1) * w as usize * 4].copy_from_slice(src);
            }
            cpu.Unmap()?;
            unpremultiply(&mut px);
            Ok(Frame {
                width: w,
                height: h,
                stride: w * 4,
                bgra: px,
            })
        }
    }

    /// Attaches a swap chain for a panel of `w` x `h` physical pixels.
    pub fn create_swap_chain(&mut self, w: u32, h: u32) -> Result<IDXGISwapChain1> {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let dxgi: IDXGIDevice = self.gfx.d3d.cast()?;
            let adapter = dxgi.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
                ..Default::default()
            };
            let chain = factory.CreateSwapChainForComposition(&self.gfx.d3d, &desc, None)?;
            self.swap = Some(Swap {
                chain: chain.clone(),
                target: None,
                w,
                h,
            });
            Ok(chain)
        }
    }

    /// The panel shows one buffer pixel per DIP unless told otherwise;
    /// buffers are in physical pixels, so scale them down.
    pub fn set_scale(&self, scale: f32) -> Result<()> {
        let Some(s) = self.swap.as_ref() else {
            return Ok(());
        };
        let s2: IDXGISwapChain2 = s.chain.cast()?;
        let k = 1.0 / scale.max(0.1);
        unsafe {
            s2.SetMatrixTransform(&DXGI_MATRIX_3X2_F {
                _11: k,
                _22: k,
                ..Default::default()
            })
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        let Some(s) = self.swap.as_mut() else {
            return Ok(());
        };
        if s.w == w && s.h == h {
            return Ok(());
        }
        s.target = None;
        unsafe {
            self.dc.SetTarget(None::<&ID2D1Image>);
            s.chain
                .ResizeBuffers(2, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        s.w = w;
        s.h = h;
        Ok(())
    }

    /// Draws the composed document and the adorners into the swap chain.
    /// `scale` is the panel's composition scale (physical px per DIP).
    pub fn present(
        &mut self,
        view: &View,
        ov: &Overlay,
        scale: f32,
        live: Option<&Item>,
    ) -> Result<()> {
        let Some(s) = self.swap.as_mut() else {
            return Ok(());
        };
        unsafe {
            if s.target.is_none() {
                let surface: IDXGISurface = s.chain.GetBuffer(0)?;
                s.target = Some(self.dc.CreateBitmapFromDxgiSurface(
                    &surface,
                    Some(&bitmap_props(
                        D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    )),
                )?);
            }
            let target = s.target.clone().unwrap();
            let chain = s.chain.clone();
            self.dc.SetTarget(&target);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(Rgba::TRANSPARENT)));
            let r = self.draw_view(view, ov, scale, live);
            let end = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None::<&ID2D1Image>);
            r?;
            end?;
            chain.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }

    fn draw_view(
        &mut self,
        view: &View,
        ov: &Overlay,
        scale: f32,
        live: Option<&Item>,
    ) -> Result<()> {
        let o = view.origin();
        let z = view.zoom;
        // Image space -> physical pixels.
        let m = Matrix3x2::scale(z, z)
            * Matrix3x2::translation(o.x, o.y)
            * Matrix3x2::scale(scale, scale);
        let shown = ov
            .crop
            .map(|_| RectF::new(0.0, 0.0, self.width as f32, self.height as f32))
            .unwrap_or(view.image);
        let interp = if z < 1.0 {
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC
        } else if z >= 2.0 {
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_INTERPOLATION_MODE_LINEAR
        };
        unsafe {
            self.dc.SetTransform(&m);
            self.dc.DrawBitmap(
                &self.composed,
                Some(&rf(shown)),
                1.0,
                interp,
                Some(&rf(shown)),
                None,
            );
            if let Some(it) = live {
                self.dc
                    .PushAxisAlignedClip(&rf(shown), D2D1_ANTIALIAS_MODE_ALIASED);
                self.base = m;
                self.presenting = true;
                let r = self.draw_item(it);
                self.presenting = false;
                self.base = Matrix3x2::identity();
                self.dc.SetTransform(&m);
                self.dc.PopAxisAlignedClip();
                r?;
            }
            // Line widths below are in view pixels: divide by zoom.
            let px = 1.0 / z;
            if let Some(c) = ov.crop {
                let dim = self.brush(Rgba::BLACK.with_alpha(0x80))?;
                let full = RectF::new(0.0, 0.0, self.width as f32, self.height as f32);
                for r in [
                    RectF::new(full.x, full.y, full.w, c.y - full.y),
                    RectF::new(full.x, c.bottom(), full.w, full.bottom() - c.bottom()),
                    RectF::new(full.x, c.y, c.x - full.x, c.h),
                    RectF::new(c.right(), c.y, full.right() - c.right(), c.h),
                ] {
                    if r.w > 0.0 && r.h > 0.0 {
                        self.dc.FillRectangle(&rf(r), &dim);
                    }
                }
                let white = self.brush(Rgba::WHITE)?;
                let edge = self.brush(Rgba::BLACK.with_alpha(0x60))?;
                self.dc
                    .DrawRectangle(&rf(c), &white, px, None::<&ID2D1StrokeStyle>);
                // Corner and edge handles: 24x4 bars (view px), as in the
                // original's crop handles.
                let (l, t) = (24.0 * px, 4.0 * px);
                let cc = c.center();
                let bars = [
                    RectF::new(c.x - t, c.y - t, l, t),
                    RectF::new(c.x - t, c.y - t, t, l),
                    RectF::new(c.right() - l + t, c.y - t, l, t),
                    RectF::new(c.right(), c.y - t, t, l),
                    RectF::new(c.x - t, c.bottom(), l, t),
                    RectF::new(c.x - t, c.bottom() - l + t, t, l),
                    RectF::new(c.right() - l + t, c.bottom(), l, t),
                    RectF::new(c.right(), c.bottom() - l + t, t, l),
                    RectF::new(cc.x - l / 2.0, c.y - t, l, t),
                    RectF::new(cc.x - l / 2.0, c.bottom(), l, t),
                    RectF::new(c.x - t, cc.y - l / 2.0, t, l),
                    RectF::new(c.right(), cc.y - l / 2.0, t, l),
                ];
                for b in bars {
                    self.dc.FillRectangle(&rf(b), &white);
                    self.dc
                        .DrawRectangle(&rf(b), &edge, px * 0.5, None::<&ID2D1StrokeStyle>);
                }
            }
            if !ov.words.is_empty() {
                let fill = self.brush(Rgba::rgb(0x0078D4).with_alpha(0x30))?;
                for r in &ov.words {
                    self.dc.FillRectangle(&rf(*r), &fill);
                }
            }
            if let Some(r) = &ov.ruler {
                self.draw_ruler(r, px)?;
            }
            if let Some((f, linear)) = &ov.selection {
                self.draw_adorner(f, *linear, z, px)?;
            }
            if let Some((p, r)) = ov.eraser {
                let b = self.brush(if ov.dark { Rgba::WHITE } else { Rgba::BLACK })?;
                self.dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: v(p),
                        radiusX: r,
                        radiusY: r,
                    },
                    &b,
                    px,
                    None::<&ID2D1StrokeStyle>,
                );
            }
        }
        Ok(())
    }

    /// Selection adorner: a thin outline, 8 square handles and a round
    /// rotate handle above the top edge (two end handles for lines).
    fn draw_adorner(&self, f: &BoxFrame, linear: bool, z: f32, px: f32) -> Result<()> {
        unsafe {
            let white = self.brush(Rgba::WHITE)?;
            let dark = self.brush(Rgba::BLACK.with_alpha(0x98))?;
            let accent = self.brush(Rgba::rgb(0x0078D4))?;
            if !linear {
                let corners = f.corners();
                let g = self.factory().CreatePathGeometry()?;
                let sink = g.Open()?;
                sink.BeginFigure(v(corners[0]), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLines(&[v(corners[1]), v(corners[2]), v(corners[3])]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                self.dc
                    .DrawGeometry(&g, &white, 2.0 * px, None::<&ID2D1StrokeStyle>);
                self.dc.DrawGeometry(&g, &accent, px, &self.dash);
                let top = shape::handles(f, false, z)
                    .into_iter()
                    .find(|h| h.0 == shape::Handle::N)
                    .map(|h| h.1);
                let rot = shape::handles(f, false, z)
                    .into_iter()
                    .find(|h| h.0 == shape::Handle::Rotate)
                    .map(|h| h.1);
                if let (Some(a), Some(b)) = (top, rot) {
                    self.dc
                        .DrawLine(v(a), v(b), &accent, px, None::<&ID2D1StrokeStyle>);
                }
            } else {
                self.dc.DrawLine(v(f.a), v(f.b), &accent, px, &self.dash);
            }
            for (h, p) in shape::handles(f, linear, z) {
                let r = if h == shape::Handle::Rotate { 7.0 } else { 5.0 } * px;
                let e = D2D1_ELLIPSE {
                    point: v(p),
                    radiusX: r,
                    radiusY: r,
                };
                if h == shape::Handle::Rotate {
                    self.dc.FillEllipse(&e, &accent);
                    self.dc
                        .DrawEllipse(&e, &white, px, None::<&ID2D1StrokeStyle>);
                } else {
                    self.dc.FillEllipse(&e, &white);
                    self.dc
                        .DrawEllipse(&e, &dark, px, None::<&ID2D1StrokeStyle>);
                }
            }
        }
        Ok(())
    }

    fn draw_ruler(&self, r: &Ruler, px: f32) -> Result<()> {
        unsafe {
            let body = self.brush(Rgba::rgb(0xF3F3F3).with_alpha(0xD8))?;
            let ink = self.brush(Rgba::rgb(0x202020))?;
            let saved = self.current();
            self.dc
                .SetTransform(&(Matrix3x2::rotation_around(r.angle, v(r.center)) * saved));
            if r.protractor {
                let e = D2D1_ELLIPSE {
                    point: v(r.center),
                    radiusX: Ruler::RADIUS,
                    radiusY: Ruler::RADIUS,
                };
                self.dc.FillEllipse(&e, &body);
                self.dc.DrawEllipse(&e, &ink, px, None::<&ID2D1StrokeStyle>);
                for deg in (0..360).step_by(5) {
                    let len = if deg % 30 == 0 {
                        18.0
                    } else if deg % 10 == 0 {
                        12.0
                    } else {
                        6.0
                    };
                    let (s, c) = (deg as f32).to_radians().sin_cos();
                    let o = r.center.add(Pt::new(c * Ruler::RADIUS, s * Ruler::RADIUS));
                    let i = r.center.add(Pt::new(
                        c * (Ruler::RADIUS - len),
                        s * (Ruler::RADIUS - len),
                    ));
                    self.dc
                        .DrawLine(v(o), v(i), &ink, px, None::<&ID2D1StrokeStyle>);
                }
            } else {
                let rect = RectF::new(
                    r.center.x - Ruler::LENGTH / 2.0,
                    r.center.y - Ruler::WIDTH / 2.0,
                    Ruler::LENGTH,
                    Ruler::WIDTH,
                );
                self.dc.FillRectangle(&rf(rect), &body);
                self.dc
                    .DrawRectangle(&rf(rect), &ink, px, None::<&ID2D1StrokeStyle>);
                // Ticks every 10 px, longer every 50 and 100, on the top edge.
                let mut x = 0.0;
                while x <= Ruler::LENGTH {
                    let len = if (x as i32) % 100 == 0 {
                        20.0
                    } else if (x as i32) % 50 == 0 {
                        14.0
                    } else {
                        8.0
                    };
                    let p = Pt::new(rect.x + x, rect.y);
                    self.dc.DrawLine(
                        v(p),
                        v(p.add(Pt::new(0.0, len))),
                        &ink,
                        px,
                        None::<&ID2D1StrokeStyle>,
                    );
                    x += 10.0;
                }
            }
            self.dc.SetTransform(&saved);
        }
        Ok(())
    }

    fn current(&self) -> Matrix3x2 {
        let mut m = Matrix3x2::identity();
        unsafe { self.dc.GetTransform(&mut m) };
        m
    }

    /// Measures a text box: the laid out height for its width.
    pub fn text_height(&self, t: &TextBox) -> f32 {
        text_layout(&self.gfx.dwrite, t)
            .ok()
            .and_then(|l| {
                let mut m = DWRITE_TEXT_METRICS::default();
                unsafe { l.GetMetrics(&mut m).ok().map(|_| m.height) }
            })
            .unwrap_or(t.style.size * 1.4)
    }
}

fn bytes(v: &[f32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

pub fn text_layout(dw: &IDWriteFactory, t: &TextBox) -> Result<IDWriteTextLayout> {
    let st = &t.style;
    unsafe {
        let fmt = dw.CreateTextFormat(
            &HSTRING::from(st.font.as_str()),
            None,
            if st.bold {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            },
            if st.italic {
                DWRITE_FONT_STYLE_ITALIC
            } else {
                DWRITE_FONT_STYLE_NORMAL
            },
            DWRITE_FONT_STRETCH_NORMAL,
            st.size.max(1.0),
            PCWSTR(w!("").0),
        )?;
        fmt.SetTextAlignment(match st.align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        let text: Vec<u16> = t.text.encode_utf16().collect();
        let layout = dw.CreateTextLayout(&text, &fmt, t.frame.rect().w.max(1.0), 100_000.0)?;
        if st.underline {
            layout.SetUnderline(
                true,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: text.len() as u32,
                },
            )?;
        }
        Ok(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravesnip_core::edit::doc::TextStyle;
    use gravesnip_core::edit::shape::Frame as BF;

    fn checker(w: u32, h: u32) -> Frame {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = if (x / 20 + y / 20) % 2 == 0 { 240 } else { 40 };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        Frame {
            width: w,
            height: h,
            stride: w * 4,
            bgra: px,
        }
    }

    fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
        let i = (y * f.stride + x * 4) as usize;
        [f.bgra[i], f.bgra[i + 1], f.bgra[i + 2], f.bgra[i + 3]]
    }

    /// Renders a document with every kind of annotation offscreen and
    /// writes it to the scratch folder (path in GRAVESNIP_RENDER_OUT) so it
    /// can be looked at; checks a few pixels.
    #[test]
    fn offscreen_render() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let base = checker(400, 300);
        let mut s = match Surface::new(&base) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("no D2D device: {e:?}");
                return;
            }
        };
        let mut d = Doc::new(400, 300);
        let mut st = Stroke::new(Tip::Pen, Rgba::rgb(0xE81224), 6.0, Pt::new(20.0, 20.0));
        for i in 1..20 {
            st.add(Pt::new(
                20.0 + i as f32 * 15.0,
                20.0 + ((i as f32) * 0.6).sin() * 20.0,
            ));
        }
        d.push(Item::Stroke(st));
        let mut hl = Stroke::new(
            Tip::Highlighter,
            Rgba::rgb(0xFFFF00),
            20.0,
            Pt::new(10.0, 150.0),
        );
        hl.add(Pt::new(390.0, 150.0));
        d.push(Item::Stroke(hl));
        d.push(Item::Shape(Shape {
            kind: Kind::Rectangle,
            frame: BF::new(Pt::new(40.0, 60.0), Pt::new(140.0, 120.0)),
            outline: Rgba::rgb(0x0078D4),
            fill: Rgba::TRANSPARENT,
            width: 4.0,
        }));
        d.push(Item::Shape(Shape {
            kind: Kind::Oval,
            frame: BF {
                a: Pt::new(200.0, 60.0),
                b: Pt::new(300.0, 120.0),
                rot: 20.0,
            },
            outline: Rgba::rgb(0x00CC6A),
            fill: Rgba::rgb(0xFFFFFF).with_alpha(128),
            width: 3.0,
        }));
        d.push(Item::Shape(Shape {
            kind: Kind::Arrow,
            frame: BF::new(Pt::new(40.0, 260.0), Pt::new(200.0, 200.0)),
            outline: Rgba::BLACK,
            fill: Rgba::TRANSPARENT,
            width: 4.0,
        }));
        d.push(Item::Shape(Shape {
            kind: Kind::Emoji("\u{1F44D}".into()),
            frame: BF::new(Pt::new(320.0, 200.0), Pt::new(380.0, 260.0)),
            outline: Rgba::BLACK,
            fill: Rgba::TRANSPARENT,
            width: 1.0,
        }));
        d.push(Item::Text(TextBox {
            frame: BF::new(Pt::new(220.0, 180.0), Pt::new(320.0, 220.0)),
            text: "Hello".into(),
            style: TextStyle {
                highlight: Rgba::rgb(0xFFFF00),
                underline: true,
                ..Default::default()
            },
        }));
        d.add_redactions(&[RectF::new(360.0, 10.0, 30.0, 10.0)], None);
        s.compose(&d, None).unwrap();
        let out = s.export(d.crop).unwrap();
        assert_eq!((out.width, out.height), (400, 300));
        // Redaction is black, opaque.
        assert_eq!(px(&out, 370, 15), [0, 0, 0, 255]);
        // Highlighter over a light square turns yellow (blue channel drops),
        // over a dark square it stays dark.
        let light_x = (0..400).find(|x| px(&base, *x, 150)[0] == 240).unwrap();
        let light = px(&out, light_x + 5, 150);
        let dark_x = (0..400).find(|x| px(&base, *x, 150)[0] == 40).unwrap();
        let dark = px(&out, dark_x + 5, 150);
        assert!(
            light[0] < 30 && light[1] > 200 && light[2] > 200,
            "{light:?}"
        );
        assert!(dark[0] <= 40 && dark[1] <= 40, "{dark:?}");
        // Cropped export.
        let c = s.export(RectF::new(10.0, 10.0, 50.0, 40.0)).unwrap();
        assert_eq!((c.width, c.height), (50, 40));
        if let Ok(p) = std::env::var("GRAVESNIP_RENDER_OUT") {
            crate::imaging::save(&out, std::path::Path::new(&p)).unwrap();
        }
    }
}
