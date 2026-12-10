//! Capture overlay: one borderless topmost window per monitor showing the
//! frozen frame, dimmed, with the selection cut out and the mode toolbar.
//!
//! All state lives on the UI thread in `STATE`. The overlay never blocks:
//! when the user finishes, the outcome is stored and WM_APP_OVERLAY_DONE is
//! posted to the resident window, which handles clipboard, toast and save.

#[allow(dead_code)]
mod acrylic;
mod anim;
#[allow(dead_code)]
mod color;
#[allow(dead_code)]
mod ink;
#[allow(dead_code)]
mod keys;
#[allow(dead_code)]
mod layout;
#[allow(dead_code)]
mod style;
#[allow(dead_code)]
mod textsel;

use crate::capture::{Frame, Monitor};
use crate::design::Overlay as D;
use crate::glyphs;
use snip_core::geometry::{self, Grip, Point, Rect};
use snip_core::uri::{Mode, ModeSet};
use std::cell::RefCell;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_OVERLAY_DONE: u32 = WM_APP + 10;
const TIMER_ANIM: usize = 7;
/// Test hook: renders every overlay window offscreen into
/// `$SNIP_RS_TEST_DUMP/state-<wparam>-<monitor>.png`.
pub const WM_APP_TEST_DUMP: u32 = WM_APP + 77;

fn dump_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("SNIP_RS_TEST_DUMP").map(std::path::PathBuf::from)
}

/// Area the capture animation flashes, in virtual desktop pixels.
#[derive(Clone, Debug)]
enum Area {
    Rect(Rect),
    Path(Vec<Point>),
}

/// The closing animation that plays after a snip. The outcome has already
/// been handed to the resident window when this starts, so the clipboard
/// never waits for it.
struct Anim {
    kind: anim::Kind,
    area: Area,
    start: std::time::Instant,
    first_frame: std::cell::Cell<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Snip,
    Record,
}

/// What the overlay was asked to do.
#[derive(Clone)]
pub struct Request {
    pub mode: Mode,
    pub enabled: ModeSet,
    pub kind: Kind,
    /// Show the snip/record switch on the toolbar.
    pub allow_kind_switch: bool,
}

pub enum Outcome {
    Cancelled,
    /// Image snip: the cropped frame (freeform outside area is white, like
    /// the original) and its rectangle in virtual desktop pixels.
    Image { frame: Frame, rect: Rect, mode: Mode, t_release: std::time::Instant },
    /// Recording region chosen.
    RecordRegion { rect: Rect, monitor: Monitor },
    /// Toolbar asked for another tool on the frozen image.
    TextExtract { frame: Frame, rect: Rect },
}

struct Win {
    hwnd: HWND,
    mon: Monitor,
    frame: Frame,
    rt: Option<ID2D1HwndRenderTarget>,
    bmp: Option<ID2D1Bitmap>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Drag {
    None,
    /// Drawing a new rectangle from `start`.
    New,
    /// Adjusting an existing selection through a grip.
    Grip(Grip),
    Freeform,
}

struct State {
    req: Request,
    mode: Mode,
    kind: Kind,
    wins: Vec<Win>,
    vrect: Rect,
    start: Point,
    cur: Point,
    sel: Option<Rect>,
    drag: Drag,
    last: Point,
    path: Vec<Point>,
    windows: Vec<(HWND, Rect)>,
    hover_tool: Option<usize>,
    pressed_tool: Option<usize>,
    notify: HWND,
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    shown_at: std::time::Instant,
    anim: Option<Anim>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static OUTCOME: RefCell<Option<Outcome>> = const { RefCell::new(None) };
}

pub fn take_outcome() -> Option<Outcome> {
    OUTCOME.with(|o| o.borrow_mut().take())
}

/// True while the overlay takes input. An overlay that is only playing its
/// closing animation does not count: a new activation replaces it.
pub fn is_open() -> bool {
    STATE.with(|s| s.borrow().as_ref().is_some_and(|st| st.anim.is_none()))
}

fn is_animating() -> bool {
    STATE.with(|s| s.borrow().as_ref().is_some_and(|st| st.anim.is_some()))
}

fn class() -> PCWSTR {
    w!("snip-rs.overlay")
}

pub fn register_class() {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: class(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

/// Visible top level windows in z-order, for window mode hit testing.
fn top_windows(exclude: &[HWND]) -> Vec<(HWND, Rect)> {
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let v = &mut *(lp.0 as *mut Vec<(HWND, Rect)>);
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        if cloaked != 0 {
            return true.into();
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return true.into();
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, 16).is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
        let rr = Rect::new(r.left, r.top, r.right, r.bottom);
        if rr.width() > 1 && rr.height() > 1 {
            v.push((h, rr));
        }
        true.into()
    }
    let mut v: Vec<(HWND, Rect)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.retain(|(h, _)| !exclude.contains(h));
    v
}

pub fn open(notify: HWND, monitors: Vec<Monitor>, frames: Vec<Frame>, req: Request) {
    if is_animating() {
        close();
    }
    if is_open() {
        restart(req);
        return;
    }
    let factory: ID2D1Factory =
        unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.expect("d2d factory");
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.expect("dwrite");
    let vrect = crate::capture::virtual_rect(&monitors);
    let windows = top_windows(&[]);
    let mut wins = Vec::new();
    for (m, f) in monitors.into_iter().zip(frames) {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class(),
                w!("snip-rs overlay"),
                WS_POPUP,
                m.rect.left,
                m.rect.top,
                m.rect.width(),
                m.rect.height(),
                None,
                None,
                None,
                None,
            )
        };
        let Ok(hwnd) = hwnd else { continue };
        unsafe {
            // Keep our own overlay out of any capture, including our own.
            if std::env::var_os("SNIP_RS_TEST_CAPTURABLE").is_none() {
                let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            }
            let off: u32 = 1;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as _, 4);
        }
        wins.push(Win { hwnd, mon: m, frame: f, rt: None, bmp: None });
    }
    let mode = req.mode;
    let kind = req.kind;
    let mut st = State {
        req,
        mode,
        kind,
        wins,
        vrect,
        start: Point::default(),
        cur: Point::default(),
        sel: None,
        drag: Drag::None,
        last: Point::default(),
        path: Vec::new(),
        windows,
        hover_tool: None,
        pressed_tool: None,
        notify,
        factory,
        dwrite,
        shown_at: std::time::Instant::now(),
        anim: None,
    };
    for w in st.wins.iter_mut() {
        create_target(&st.factory, w);
    }
    let hwnds: Vec<HWND> = st.wins.iter().map(|w| w.hwnd).collect();
    st.windows.retain(|(h, _)| !hwnds.contains(h));
    STATE.with(|s| *s.borrow_mut() = Some(st));
    for h in &hwnds {
        unsafe {
            let _ = ShowWindow(*h, SW_SHOW);
            let _ = UpdateWindow(*h);
        }
    }
    if let Some(h) = hwnds.first() {
        unsafe {
            // Hotkey launches come from the shell; take focus so Esc works.
            let _ = SetForegroundWindow(*h);
            let _ = SetFocus(Some(*h));
        }
    }
}

/// A new activation while the overlay is open restarts the selection on
/// the same windows instead of making new ones.
pub fn restart(req: Request) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.mode = req.mode;
            st.kind = req.kind;
            st.req = req;
            st.sel = None;
            st.drag = Drag::None;
            st.path.clear();
            unsafe {
                let _ = ReleaseCapture();
            }
            for w in &st.wins {
                unsafe {
                    let _ = InvalidateRect(Some(w.hwnd), None, false);
                    let _ = SetWindowPos(w.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
                }
            }
            if let Some(w) = st.wins.first() {
                unsafe {
                    let _ = SetForegroundWindow(w.hwnd);
                }
            }
        }
    });
}

pub fn close() {
    let st = STATE.with(|s| s.borrow_mut().take());
    if let Some(st) = st {
        unsafe {
            let _ = ReleaseCapture();
        }
        for w in st.wins {
            unsafe {
                let _ = DestroyWindow(w.hwnd);
            }
        }
    }
}

/// Used by the watchdog: destroy whatever is left without touching state
/// that might be poisoned.
pub fn force_close_all() {
    unsafe {
        let mut h = FindWindowExW(None, None, class(), None).unwrap_or_default();
        while !h.is_invalid() {
            let next = FindWindowExW(None, Some(h), class(), None).unwrap_or_default();
            let _ = DestroyWindow(h);
            h = next;
        }
    }
    STATE.with(|s| {
        if let Ok(mut b) = s.try_borrow_mut() {
            *b = None;
        }
    });
}

fn create_target(factory: &ID2D1Factory, w: &mut Win) {
    unsafe {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: w.hwnd,
            pixelSize: D2D_SIZE_U { width: w.mon.rect.width() as u32, height: w.mon.rect.height() as u32 },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        let Ok(rt) = factory.CreateHwndRenderTarget(&props, &hp) else { return };
        let bp = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        w.bmp = rt
            .CreateBitmap(
                D2D_SIZE_U { width: w.frame.width, height: w.frame.height },
                Some(w.frame.bgra.as_ptr() as _),
                w.frame.stride,
                &bp,
            )
            .ok();
        w.rt = Some(rt);
    }
}

fn rf(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 }
}

fn color(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 0xFF) as f32 / 255.0,
        g: ((c >> 8) & 0xFF) as f32 / 255.0,
        b: (c & 0xFF) as f32 / 255.0,
        a,
    }
}

/// Toolbar buttons in order. Which ones appear depends on the request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    KindSnip,
    KindRecord,
    Mode(Mode),
    Close,
}

fn tools(st: &State) -> Vec<Tool> {
    let mut v = Vec::new();
    if st.req.allow_kind_switch {
        v.push(Tool::KindSnip);
        v.push(Tool::KindRecord);
    }
    if st.kind == Kind::Snip {
        for m in [Mode::Rectangle, Mode::Window, Mode::Fullscreen, Mode::Freeform] {
            if st.req.enabled.contains(m) || st.req.enabled.is_empty() {
                v.push(Tool::Mode(m));
            }
        }
    }
    v.push(Tool::Close);
    v
}

/// Toolbar rectangles in client coordinates of the monitor window that
/// hosts the toolbar (the primary one, or the first one).
fn toolbar_layout(st: &State, win: &Win) -> (Rect, Vec<(Tool, Rect)>) {
    let s = win.mon.dpi;
    let px = |d: f64| geometry::to_px(d, s);
    let ts = tools(st);
    let btn = px(D::BUTTON);
    let gap = px(D::BUTTON_GAP);
    let pad = px(D::TOOLBAR_PAD);
    let sep = px(D::SEPARATOR_SPACE);
    let mut x = pad;
    let mut out = Vec::new();
    let mut prev: Option<Tool> = None;
    for t in &ts {
        if let Some(p) = prev {
            let group = |t: &Tool| match t {
                Tool::KindSnip | Tool::KindRecord => 0,
                Tool::Mode(_) => 1,
                Tool::Close => 2,
            };
            x += if group(&p) != group(t) { sep } else { gap };
        }
        out.push((*t, Rect::xywh(x, pad, btn, btn)));
        x += btn;
        prev = Some(*t);
    }
    let w = x + pad;
    let h = btn + 2 * pad;
    let left = (win.mon.rect.width() - w) / 2;
    let top = px(D::TOOLBAR_TOP);
    let bar = Rect::xywh(left, top, w, h);
    (bar, out.into_iter().map(|(t, r)| (t, r.offset(left, top))).collect())
}

fn toolbar_win(st: &State) -> usize {
    st.wins.iter().position(|w| w.mon.primary).unwrap_or(0)
}

fn paint(st: &mut State, idx: usize) {
    let w = &st.wins[idx];
    let Some(rt) = w.rt.clone() else { return };
    let bmp = w.bmp.clone();
    render(st, idx, &rt, bmp.as_ref(), None);
}

fn path_geometry(st: &State, p: &[Point], origin: Point) -> Option<ID2D1PathGeometry> {
    if p.len() < 2 {
        return None;
    }
    unsafe {
        let geo = st.factory.CreatePathGeometry().ok()?;
        let sink = geo.Open().ok()?;
        let f = |q: &Point| windows_numerics::Vector2::new((q.x - origin.x) as f32, (q.y - origin.y) as f32);
        sink.BeginFigure(f(&p[0]), D2D1_FIGURE_BEGIN_FILLED);
        for q in &p[1..] {
            sink.AddLine(f(q));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close().ok()?;
        Some(geo)
    }
}

/// Dims `full` except `hole` (client coordinates) with four bands.
unsafe fn dim_around(rt: &ID2D1RenderTarget, full: &Rect, hole: &Rect, brush: &ID2D1SolidColorBrush) {
    if hole.is_empty() {
        rt.FillRectangle(&rf(full), brush);
        return;
    }
    for band in [
        Rect::new(0, 0, full.right, hole.top),
        Rect::new(0, hole.bottom, full.right, full.bottom),
        Rect::new(0, hole.top, hole.left, hole.bottom),
        Rect::new(hole.right, hole.top, full.right, hole.bottom),
    ] {
        if !band.is_empty() {
            rt.FillRectangle(&rf(&band), brush);
        }
    }
}

/// Draws one monitor window. `t_ms` pins the animation clock (frame dumps);
/// otherwise the animation runs on wall time.
fn render(st: &State, idx: usize, rt: &ID2D1RenderTarget, bmp: Option<&ID2D1Bitmap>, t_ms: Option<f64>) {
    let tb = toolbar_win(st);
    let (bar, tools_now) = if idx == tb { toolbar_layout(st, &st.wins[idx]) } else { (Rect::default(), vec![]) };
    let w = &st.wins[idx];
    let origin = Point::new(w.mon.rect.left, w.mon.rect.top);
    let to_client = |r: &Rect| r.offset(-origin.x, -origin.y);
    let full = Rect::xywh(0, 0, w.mon.rect.width(), w.mon.rect.height());
    let dpi = w.mon.dpi;
    let frame = st.anim.as_ref().map(|a| {
        let t = t_ms.unwrap_or_else(|| a.start.elapsed().as_secs_f64() * 1000.0);
        (a, anim::at(a.kind, t))
    });
    unsafe {
        rt.BeginDraw();
        rt.SetTransform(&windows_numerics::Matrix3x2::identity());
        if let Some(b) = bmp {
            rt.DrawBitmap(b, Some(&rf(&full)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None);
        }
        if let Some((a, f)) = &frame {
            if t_ms.is_none() && !a.first_frame.replace(true) {
                crate::metrics::event("anim_first_frame", &[("since_release_ms", a.start.elapsed().as_secs_f64() * 1000.0)]);
            }
            draw_capture_anim(st, rt, bmp, a, f, &full, origin, dpi);
            if !bar.is_empty() && f.toolbar_opacity > 0.0 {
                let dy = geometry::to_px(f.toolbar_dy, dpi) as f32;
                if let Ok(layer) = rt.CreateLayer(None) {
                    let params = D2D1_LAYER_PARAMETERS {
                        contentBounds: D2D_RECT_F { left: f32::MIN, top: f32::MIN, right: f32::MAX, bottom: f32::MAX },
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: windows_numerics::Matrix3x2::identity(),
                        opacity: f.toolbar_opacity as f32,
                        ..Default::default()
                    };
                    rt.SetTransform(&windows_numerics::Matrix3x2::translation(0.0, dy));
                    rt.PushLayer(&params, &layer);
                    draw_toolbar(st, rt, &bar, &tools_now, dpi);
                    rt.PopLayer();
                    rt.SetTransform(&windows_numerics::Matrix3x2::identity());
                }
            }
            let _ = rt.EndDraw(None, None);
            return;
        }
        let dim = rt.CreateSolidColorBrush(&color(0x000000, D::DIM_ALPHA), None).unwrap();
        let sel_now = current_selection(st);
        match &sel_now {
            Some(Sel::Rect(r)) => {
                let r = to_client(r).intersect(&full);
                dim_around(rt, &full, &r, &dim);
                if !r.is_empty() {
                    let br = rt.CreateSolidColorBrush(&color(D::SELECTION_BORDER, 1.0), None).unwrap();
                    let t = geometry::to_px(D::SELECTION_BORDER_WIDTH, dpi) as f32;
                    let fr = rf(&r);
                    rt.DrawRectangle(
                        &D2D_RECT_F { left: fr.left + t / 2.0, top: fr.top + t / 2.0, right: fr.right - t / 2.0, bottom: fr.bottom - t / 2.0 },
                        &br,
                        t,
                        None,
                    );
                    if st.drag == Drag::None && st.mode == Mode::Rectangle {
                        draw_handles(rt, &r, dpi);
                    }
                }
            }
            Some(Sel::Path(p)) => {
                rt.FillRectangle(&rf(&full), &dim);
                if let (Some(geo), Some(b)) = (path_geometry(st, p, origin), bmp) {
                    if let Ok(bb) = rt.CreateBitmapBrush(b, None, None) {
                        rt.FillGeometry(&geo, &bb, None);
                    }
                    let br = rt.CreateSolidColorBrush(&color(D::SELECTION_BORDER, 1.0), None).unwrap();
                    rt.DrawGeometry(&geo, &br, geometry::to_px(D::SELECTION_BORDER_WIDTH, dpi) as f32, None);
                }
            }
            None => {
                rt.FillRectangle(&rf(&full), &dim);
            }
        }
        // Size readout next to the cursor while drawing a rectangle.
        if let Some(Sel::Rect(r)) = &sel_now {
            if matches!(st.drag, Drag::New | Drag::Grip(_)) && full.contains(Point::new(st.cur.x - origin.x, st.cur.y - origin.y)) {
                draw_readout(st, rt, r, Point::new(st.cur.x - origin.x, st.cur.y - origin.y), dpi);
            }
        }
        if !bar.is_empty() {
            draw_toolbar(st, rt, &bar, &tools_now, dpi);
        }
        let _ = rt.EndDraw(None, None);
    }
}

/// One frame of the capture feedback: the dim fading out around the
/// captured area, the accent flash and the white outline.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_capture_anim(st: &State, rt: &ID2D1RenderTarget, bmp: Option<&ID2D1Bitmap>, a: &Anim, f: &anim::Frame, full: &Rect, origin: Point, dpi: u32) {
    let accent = crate::theme::accent();
    let dim_a = D::DIM_ALPHA * f.smoke as f32;
    match &a.area {
        Area::Rect(r) => {
            let r = r.offset(-origin.x, -origin.y).intersect(full);
            if a.kind == anim::Kind::ScreenshotTaken && dim_a > 0.0 {
                let dim = rt.CreateSolidColorBrush(&color(0x000000, dim_a), None).unwrap();
                dim_around(rt, full, &r, &dim);
            }
            if r.is_empty() {
                return;
            }
            if f.flash > 0.0 {
                let b = rt.CreateSolidColorBrush(&color(accent, f.flash as f32), None).unwrap();
                rt.FillRectangle(&rf(&r), &b);
            }
            if f.outline > 0.0 {
                // XAML strokes a Rectangle inside its bounds.
                let t = geometry::to_px(D::FLASH_OUTLINE, dpi) as f32;
                let fr = rf(&r);
                let b = rt.CreateSolidColorBrush(&color(0xFFFFFF, f.outline as f32), None).unwrap();
                rt.DrawRectangle(
                    &D2D_RECT_F { left: fr.left + t / 2.0, top: fr.top + t / 2.0, right: fr.right - t / 2.0, bottom: fr.bottom - t / 2.0 },
                    &b,
                    t,
                    None,
                );
            }
        }
        Area::Path(p) => {
            if dim_a > 0.0 {
                let dim = rt.CreateSolidColorBrush(&color(0x000000, dim_a), None).unwrap();
                rt.FillRectangle(&rf(full), &dim);
            }
            if let Some(geo) = path_geometry(st, p, origin) {
                if let Some(b) = bmp {
                    if let Ok(bb) = rt.CreateBitmapBrush(b, None, None) {
                        rt.FillGeometry(&geo, &bb, None);
                    }
                }
                if f.freeform > 0.0 {
                    let b = rt.CreateSolidColorBrush(&color(accent, f.freeform as f32), None).unwrap();
                    rt.FillGeometry(&geo, &b, None);
                }
            }
        }
    }
}

unsafe fn draw_handles(rt: &ID2D1RenderTarget, r: &Rect, dpi: u32) {
    let s = geometry::to_px(D::HANDLE_SIZE, dpi) as f32;
    let fill = rt.CreateSolidColorBrush(&color(0xFFFFFF, 1.0), None).unwrap();
    let edge = rt.CreateSolidColorBrush(&color(0x000000, 0.6), None).unwrap();
    let (l, t, rr, b) = (r.left as f32, r.top as f32, r.right as f32, r.bottom as f32);
    let (mx, my) = ((l + rr) / 2.0, (t + b) / 2.0);
    for (x, y) in [(l, t), (mx, t), (rr, t), (l, my), (rr, my), (l, b), (mx, b), (rr, b)] {
        let e = D2D1_ELLIPSE { point: windows_numerics::Vector2::new(x, y), radiusX: s / 2.0, radiusY: s / 2.0 };
        rt.FillEllipse(&e, &fill);
        rt.DrawEllipse(&e, &edge, 1.0, None);
    }
}

unsafe fn draw_readout(st: &State, rt: &ID2D1RenderTarget, r: &Rect, at: Point, dpi: u32) {
    let text: Vec<u16> = geometry::size_readout(r).encode_utf16().collect();
    let size = geometry::to_px(D::READOUT_FONT, dpi) as f32;
    let Ok(fmt) = st.dwrite.CreateTextFormat(
        w!("Segoe UI Variable Text"),
        None,
        DWRITE_FONT_WEIGHT_REGULAR,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size,
        w!(""),
    ) else {
        return;
    };
    let Ok(layout) = st.dwrite.CreateTextLayout(&text, &fmt, 1000.0, 100.0) else { return };
    let mut m = DWRITE_TEXT_METRICS::default();
    let _ = layout.GetMetrics(&mut m);
    let pad = geometry::to_px(6.0, dpi) as f32;
    let off = geometry::to_px(16.0, dpi) as f32;
    let x = at.x as f32 + off;
    let y = at.y as f32 + off;
    let bg = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: x, top: y, right: x + m.width + 2.0 * pad, bottom: y + m.height + pad },
        radiusX: geometry::to_px(4.0, dpi) as f32,
        radiusY: geometry::to_px(4.0, dpi) as f32,
    };
    let b = rt.CreateSolidColorBrush(&color(D::TOOLBAR_BG_DARK, 0.92), None).unwrap();
    rt.FillRoundedRectangle(&bg, &b);
    let fg = rt.CreateSolidColorBrush(&color(0xFFFFFF, 1.0), None).unwrap();
    rt.DrawTextLayout(windows_numerics::Vector2::new(x + pad, y + pad / 2.0), &layout, &fg, D2D1_DRAW_TEXT_OPTIONS_NONE);
}

unsafe fn draw_toolbar(st: &State, rt: &ID2D1RenderTarget, bar: &Rect, items: &[(Tool, Rect)], dpi: u32) {
    let px = |d: f64| geometry::to_px(d, dpi) as f32;
    let dark = crate::theme::is_dark();
    let (bg, fg, stroke, hover, sel) = if dark {
        (D::TOOLBAR_BG_DARK, 0xFFFFFF, D::TOOLBAR_STROKE_DARK, D::BUTTON_HOVER_DARK, D::BUTTON_SELECTED_DARK)
    } else {
        (D::TOOLBAR_BG_LIGHT, 0x1A1A1A, D::TOOLBAR_STROKE_LIGHT, D::BUTTON_HOVER_LIGHT, D::BUTTON_SELECTED_LIGHT)
    };
    let rr = D2D1_ROUNDED_RECT { rect: rf(bar), radiusX: px(D::TOOLBAR_RADIUS), radiusY: px(D::TOOLBAR_RADIUS) };
    let bgb = rt.CreateSolidColorBrush(&color(bg, 1.0), None).unwrap();
    rt.FillRoundedRectangle(&rr, &bgb);
    let sb = rt.CreateSolidColorBrush(&color(stroke, 1.0), None).unwrap();
    rt.DrawRoundedRectangle(&rr, &sb, 1.0, None);
    let Ok(fmt) = st.dwrite.CreateTextFormat(
        &HSTRING::from(glyphs::font_family()),
        None,
        DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        px(D::GLYPH_SIZE),
        w!(""),
    ) else {
        return;
    };
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let fgb = rt.CreateSolidColorBrush(&color(fg, 1.0), None).unwrap();
    let accent = rt.CreateSolidColorBrush(&color(crate::theme::accent(), 1.0), None).unwrap();
    for (i, (t, r)) in items.iter().enumerate() {
        let selected = match t {
            Tool::Mode(m) => *m == st.mode,
            Tool::KindSnip => st.kind == Kind::Snip,
            Tool::KindRecord => st.kind == Kind::Record,
            Tool::Close => false,
        };
        let br = D2D1_ROUNDED_RECT { rect: rf(r), radiusX: px(D::BUTTON_RADIUS), radiusY: px(D::BUTTON_RADIUS) };
        if selected {
            let b = rt.CreateSolidColorBrush(&color(sel, 1.0), None).unwrap();
            rt.FillRoundedRectangle(&br, &b);
        } else if st.hover_tool == Some(i) {
            let b = rt.CreateSolidColorBrush(&color(hover, 1.0), None).unwrap();
            rt.FillRoundedRectangle(&br, &b);
        }
        let g: Vec<u16> = glyphs::for_tool(*t).encode_utf16().collect();
        let brush: &ID2D1SolidColorBrush = if selected && !matches!(t, Tool::Close) { &accent } else { &fgb };
        rt.DrawText(&g, &fmt, &rf(r), brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
    }
    let _ = st.pressed_tool;
}

enum Sel {
    Rect(Rect),
    Path(Vec<Point>),
}

fn current_selection(st: &State) -> Option<Sel> {
    match st.mode {
        Mode::Freeform => {
            if st.path.is_empty() {
                None
            } else {
                Some(Sel::Path(st.path.clone()))
            }
        }
        Mode::Window if st.drag == Drag::None => window_at(st, st.cur).map(Sel::Rect),
        Mode::Fullscreen => st.wins.iter().find(|w| w.mon.rect.contains(st.cur)).map(|w| Sel::Rect(w.mon.rect)),
        _ => match st.drag {
            Drag::New => Some(Sel::Rect(Rect::from_drag(st.start, st.cur))),
            _ => st.sel.map(Sel::Rect),
        },
    }
}

fn window_at(st: &State, p: Point) -> Option<Rect> {
    st.windows.iter().find(|(_, r)| r.contains(p)).map(|(_, r)| r.intersect(&st.vrect))
}

fn lparam_point(hwnd: HWND, lp: LPARAM) -> Point {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    Point::new(x + r.left, y + r.top)
}

fn win_index(st: &State, hwnd: HWND) -> Option<usize> {
    st.wins.iter().position(|w| w.hwnd == hwnd)
}

fn invalidate_all(st: &State) {
    for w in &st.wins {
        unsafe {
            let _ = InvalidateRect(Some(w.hwnd), None, false);
        }
    }
}

fn tool_at(st: &State, p: Point) -> Option<(usize, Tool)> {
    let i = toolbar_win(st);
    let w = st.wins.get(i)?;
    let (bar, items) = toolbar_layout(st, w);
    let c = Point::new(p.x - w.mon.rect.left, p.y - w.mon.rect.top);
    if !bar.contains(c) {
        return None;
    }
    items.iter().enumerate().find(|(_, (_, r))| r.contains(c)).map(|(i, (t, _))| (i, *t))
}

fn in_toolbar(st: &State, p: Point) -> bool {
    let i = toolbar_win(st);
    let Some(w) = st.wins.get(i) else { return false };
    let (bar, _) = toolbar_layout(st, w);
    bar.contains(Point::new(p.x - w.mon.rect.left, p.y - w.mon.rect.top))
}

/// Builds the outcome from the frozen frames. Runs on mouse up, so it is
/// on the clipboard latency path: only a crop, no encoding.
fn finish_image(st: &State, r: Rect, path: Option<&[Point]>) -> Option<Outcome> {
    let r = r.intersect(&st.vrect);
    if r.is_empty() {
        return None;
    }
    let mut out = Frame { width: r.width() as u32, height: r.height() as u32, stride: r.width() as u32 * 4, bgra: vec![255u8; (r.width() * r.height() * 4) as usize] };
    for w in &st.wins {
        let part = r.intersect(&w.mon.rect);
        if part.is_empty() {
            continue;
        }
        let local = part.offset(-w.mon.rect.left, -w.mon.rect.top);
        let c = w.frame.crop(&local);
        let (dx, dy) = ((part.left - r.left) as usize, (part.top - r.top) as usize);
        for y in 0..c.height as usize {
            let s = &c.bgra[y * c.stride as usize..y * c.stride as usize + c.width as usize * 4];
            let o = (dy + y) * out.stride as usize + dx * 4;
            out.bgra[o..o + s.len()].copy_from_slice(s);
        }
    }
    if let Some(p) = path {
        // Outside the freeform shape the original fills white.
        for y in 0..out.height as i32 {
            for x in 0..out.width as i32 {
                if !geometry::polygon_contains(p, x + r.left, y + r.top) {
                    let o = (y as usize * out.stride as usize) + x as usize * 4;
                    out.bgra[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
        }
    }
    Some(Outcome::Image { frame: out, rect: r, mode: st.mode, t_release: std::time::Instant::now() })
}

fn done(notify: HWND, o: Outcome) {
    let area = match &o {
        Outcome::Image { rect, mode: Mode::Fullscreen, .. } => Some((anim::Kind::SnapshotTaken, Area::Rect(*rect))),
        Outcome::Image { mode: Mode::Freeform, .. } => {
            let p = STATE.with(|s| s.borrow().as_ref().map(|st| st.path.clone())).unwrap_or_default();
            Some((anim::Kind::ScreenshotTaken, Area::Path(p)))
        }
        Outcome::Image { rect, .. } => Some((anim::Kind::ScreenshotTaken, Area::Rect(*rect))),
        _ => None,
    };
    OUTCOME.with(|x| *x.borrow_mut() = Some(o));
    // The resident window takes the outcome (clipboard first) before any
    // animation frame is painted: posted messages are handled before
    // WM_PAINT and WM_TIMER.
    unsafe {
        let _ = PostMessageW(Some(notify), WM_APP_OVERLAY_DONE, WPARAM(0), LPARAM(0));
    }
    match area {
        Some((kind, area)) if !anim_disabled() => start_anim(kind, area),
        _ => close(),
    }
}

/// `SNIP_RS_NO_ANIM=1` closes the overlay at once, like before.
fn anim_disabled() -> bool {
    std::env::var_os("SNIP_RS_NO_ANIM").is_some()
}

fn start_anim(kind: anim::Kind, area: Area) {
    let dump = STATE.with(|s| {
        let mut b = s.borrow_mut();
        let st = b.as_mut()?;
        st.anim = Some(Anim { kind, area, start: std::time::Instant::now(), first_frame: std::cell::Cell::new(false) });
        st.drag = Drag::None;
        st.hover_tool = None;
        st.pressed_tool = None;
        unsafe {
            let _ = ReleaseCapture();
            if let Some(w) = st.wins.first() {
                SetTimer(Some(w.hwnd), TIMER_ANIM, 10, None);
            }
        }
        invalidate_all(st);
        dump_dir()
    });
    if let Some(dir) = dump {
        STATE.with(|s| {
            if let Some(st) = s.borrow().as_ref() {
                dump_anim(st, &dir);
            }
        });
    }
}

/// Test hook: renders the animation at fixed times into PNGs, one set per
/// monitor window (`anim-<monitor>-<ms>.png`), without touching the screen.
fn dump_anim(st: &State, dir: &std::path::Path) {
    for i in 0..st.wins.len() {
        for t in [0.0, 50.0, 100.0, 167.0, 250.0, 300.0] {
            dump_png(st, i, Some(t), &dir.join(format!("anim-{i}-{t:03}.png")));
        }
    }
}

/// Renders monitor window `i` offscreen (software target on a WIC bitmap)
/// and saves it. Same drawing code as the screen.
fn dump_png(st: &State, i: usize, t: Option<f64>, path: &std::path::Path) {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let Some(w) = st.wins.get(i) else { return };
    let (width, height) = (w.mon.rect.width() as u32, w.mon.rect.height() as u32);
    unsafe {
        let Ok(wic) = CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) else { return };
        let Ok(wb) = wic.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad) else { return };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let Ok(rt) = st.factory.CreateWicBitmapRenderTarget(&wb, &props) else { return };
        let bp = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let bmp = rt.CreateBitmap(D2D_SIZE_U { width: w.frame.width, height: w.frame.height }, Some(w.frame.bgra.as_ptr() as _), w.frame.stride, &bp).ok();
        render(st, i, &rt, bmp.as_ref(), t);
        let mut px = vec![0u8; (width * height * 4) as usize];
        if wb.CopyPixels(std::ptr::null(), width * 4, &mut px).is_err() {
            return;
        }
        let f = Frame { width, height, stride: width * 4, bgra: px };
        let _ = crate::imaging::save(&f, path);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            BeginPaint(hwnd, &mut ps);
            STATE.with(|s| {
                if let Ok(mut b) = s.try_borrow_mut() {
                    if let Some(st) = b.as_mut() {
                        if let Some(i) = win_index(st, hwnd) {
                            paint(st, i);
                        }
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_APP_TEST_DUMP => {
            if let Some(dir) = dump_dir() {
                STATE.with(|s| {
                    if let Some(st) = s.borrow().as_ref() {
                        for i in 0..st.wins.len() {
                            dump_png(st, i, None, &dir.join(format!("state-{}-{i}.png", wp.0)));
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let p = {
                let mut c = POINT::default();
                let _ = GetCursorPos(&mut c);
                Point::new(c.x, c.y)
            };
            let cur = STATE.with(|s| {
                let b = s.borrow();
                let st = b.as_ref()?;
                if in_toolbar(st, p) {
                    return Some(IDC_ARROW);
                }
                if st.mode == Mode::Rectangle && st.drag == Drag::None {
                    if let Some(sel) = st.sel {
                        return Some(match geometry::hit_grip(&sel, p, geometry::to_px(D::GRIP_TOLERANCE, st.wins[0].mon.dpi)) {
                            Grip::N | Grip::S => IDC_SIZENS,
                            Grip::E | Grip::W => IDC_SIZEWE,
                            Grip::NE | Grip::SW => IDC_SIZENESW,
                            Grip::NW | Grip::SE => IDC_SIZENWSE,
                            Grip::Move => IDC_SIZEALL,
                            Grip::None => IDC_CROSS,
                        });
                    }
                }
                Some(IDC_CROSS)
            });
            SetCursor(Some(LoadCursorW(None, cur.unwrap_or(IDC_CROSS)).unwrap_or_default()));
            LRESULT(1)
        }
        // The closing animation ignores input; a new activation replaces it.
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_KEYDOWN if is_animating() => LRESULT(0),
        WM_TIMER if wp.0 == TIMER_ANIM => {
            let finished = STATE.with(|s| {
                let b = s.borrow();
                let Some(st) = b.as_ref() else { return true };
                let Some(a) = &st.anim else { return true };
                if anim::at(a.kind, a.start.elapsed().as_secs_f64() * 1000.0).finished {
                    return true;
                }
                invalidate_all(st);
                false
            });
            if finished {
                let _ = KillTimer(Some(hwnd), TIMER_ANIM);
                if is_animating() {
                    close();
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let p = lparam_point(hwnd, lp);
            STATE.with(|s| {
                let mut b = s.borrow_mut();
                let Some(st) = b.as_mut() else { return };
                let prev_hover = st.hover_tool;
                st.hover_tool = tool_at(st, p).map(|x| x.0);
                let moved = p != st.cur;
                st.cur = p;
                match st.drag {
                    Drag::Freeform => {
                        if st.path.last() != Some(&p) {
                            st.path.push(p);
                        }
                    }
                    Drag::Grip(g) => {
                        if let Some(sel) = st.sel {
                            let n = geometry::apply_grip(&sel, g, p.x - st.last.x, p.y - st.last.y);
                            st.sel = Some(if g == Grip::Move { n.clamp_move(&st.vrect) } else { n.intersect(&st.vrect) });
                        }
                        st.last = p;
                    }
                    _ => {}
                }
                if moved || prev_hover != st.hover_tool {
                    invalidate_all(st);
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let p = lparam_point(hwnd, lp);
            let mut finish: Option<(HWND, Outcome)> = None;
            STATE.with(|s| {
                let mut b = s.borrow_mut();
                let Some(st) = b.as_mut() else { return };
                st.cur = p;
                if let Some((i, t)) = tool_at(st, p) {
                    st.pressed_tool = Some(i);
                    match t {
                        Tool::Close => finish = Some((st.notify, Outcome::Cancelled)),
                        Tool::Mode(m) => {
                            st.mode = m;
                            st.sel = None;
                            st.path.clear();
                            if m == Mode::Fullscreen {
                                // Full screen snips right away, all monitors.
                                if let Some(o) = finish_image(st, st.vrect, None) {
                                    finish = Some((st.notify, o));
                                }
                            }
                        }
                        Tool::KindSnip => {
                            st.kind = Kind::Snip;
                            if st.mode == Mode::RectangleRecord {
                                st.mode = Mode::Rectangle;
                            }
                        }
                        Tool::KindRecord => {
                            st.kind = Kind::Record;
                            st.mode = Mode::Rectangle;
                        }
                    }
                    invalidate_all(st);
                    return;
                }
                SetCapture(hwnd);
                match st.mode {
                    Mode::Freeform => {
                        st.drag = Drag::Freeform;
                        st.path = vec![p];
                    }
                    Mode::Window | Mode::Fullscreen => {}
                    _ => {
                        let tol = geometry::to_px(D::GRIP_TOLERANCE, st.wins[0].mon.dpi);
                        let g = st.sel.map(|r| geometry::hit_grip(&r, p, tol)).unwrap_or(Grip::None);
                        if g != Grip::None && st.kind == Kind::Record {
                            st.drag = Drag::Grip(g);
                        } else {
                            st.drag = Drag::New;
                            st.start = p;
                        }
                        st.last = p;
                    }
                }
                invalidate_all(st);
            });
            if let Some((n, o)) = finish {
                done(n, o);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let t_up = std::time::Instant::now();
            let p = lparam_point(hwnd, lp);
            let _ = ReleaseCapture();
            let mut finish: Option<(HWND, Outcome)> = None;
            STATE.with(|s| {
                let mut b = s.borrow_mut();
                let Some(st) = b.as_mut() else { return };
                st.cur = p;
                if st.pressed_tool.take().is_some() {
                    return;
                }
                let drag = std::mem::replace(&mut st.drag, Drag::None);
                let out = match (st.mode, drag) {
                    (Mode::Freeform, Drag::Freeform) => {
                        let path = st.path.clone();
                        let bb = geometry::bounds_of(&path);
                        if bb.width() > 2 && bb.height() > 2 {
                            finish_image(st, bb, Some(&path))
                        } else {
                            None
                        }
                    }
                    (Mode::Window, _) => window_at(st, p).and_then(|r| finish_image(st, r, None)),
                    (Mode::Fullscreen, _) => {
                        let r = st.wins.iter().find(|w| w.mon.rect.contains(p)).map(|w| w.mon.rect);
                        r.and_then(|r| finish_image(st, r, None))
                    }
                    (_, Drag::New) => {
                        let r = Rect::from_drag(st.start, p).intersect(&st.vrect);
                        if r.width() < 2 || r.height() < 2 {
                            None
                        } else if st.kind == Kind::Record {
                            st.sel = Some(r);
                            let m = st.wins.iter().find(|w| w.mon.rect.contains(Point::new(r.left, r.top))).map(|w| w.mon.clone());
                            m.map(|monitor| Outcome::RecordRegion { rect: r, monitor })
                        } else {
                            finish_image(st, r, None)
                        }
                    }
                    _ => None,
                };
                if out.is_none() && st.mode == Mode::Freeform {
                    st.path.clear();
                }
                if let Some(mut o) = out {
                    if let Outcome::Image { t_release, .. } = &mut o {
                        *t_release = t_up;
                    }
                    finish = Some((st.notify, o));
                } else {
                    invalidate_all(st);
                }
            });
            if let Some((n, o)) = finish {
                done(n, o);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            // Right click cancels a drag in progress, like the original.
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.drag = Drag::None;
                    st.path.clear();
                    invalidate_all(st);
                }
            });
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wp.0 as u16 == VK_ESCAPE.0 {
                let n = STATE.with(|s| s.borrow().as_ref().map(|st| st.notify));
                if let Some(n) = n {
                    done(n, Outcome::Cancelled);
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATEAPP => LRESULT(0),
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn shown_ms() -> Option<f64> {
    STATE.with(|s| s.borrow().as_ref().map(|st| st.shown_at.elapsed().as_secs_f64() * 1000.0))
}

