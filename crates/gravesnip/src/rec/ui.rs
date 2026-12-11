//! Recording UI on the resident thread: a 3-2-1 countdown centred on the
//! region, then a small control bar above it. Both are topmost layered
//! windows drawn with Direct2D, never activated, and excluded from capture.
//! All visuals live in `paint_countdown` and `paint_bar`.

use super::engine::{Recording, Stats};
use crate::capture::Monitor;
use gravesnip_core::geometry::{to_px, Rect};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: windows::core::PCWSTR = w!("gravesnip.recording");
const TIMER_COUNT: usize = 1;
const TIMER_TICK: usize = 2;
const WM_APP_STARTED: u32 = WM_APP + 60;
const WM_APP_STOPPED: u32 = WM_APP + 61;
const COUNTDOWN_FROM: u32 = 3;

const GLYPH_PAUSE: &str = "\u{E769}";
const GLYPH_PLAY: &str = "\u{E768}";
const GLYPH_STOP: &str = "\u{E71A}";
const GLYPH_DELETE: &str = "\u{E74D}";
const GLYPH_MIC: &str = "\u{E720}";
const GLYPH_VOLUME: &str = "\u{E767}";
const GLYPH_CHEVRON_SMALL: &str = "\u{E96E}";
const GLYPH_CHECK: &str = "\u{E73E}";
const GLYPH_RADIO_BULLET: &str = "\u{E915}";
/// Light dismiss poll on the mic menu window.
const MENU_TIMER: usize = 7;

/// Sizes in DIPs. TUNE: first guesses until the visual pass.
struct Bar;
impl Bar {
    const HEIGHT: f64 = 44.0;
    const PAD: f64 = 6.0;
    const BUTTON: f64 = 32.0;
    const GAP: f64 = 4.0;
    const TIME_W: f64 = 64.0;
    const SEP: f64 = 9.0;
    const RADIUS: f64 = 8.0;
    const GLYPH: f64 = 16.0;
    const MARGIN: f64 = 8.0;
    const COUNTDOWN: f64 = 160.0;
    /// The mic button with a device chevron (the original's
    /// MultiMicrophoneToggleButton is 56 wide).
    const MIC_MULTI: f64 = 56.0;
    // The mic menu, like a WinUI MenuFlyout.
    const MENU_ROW: f64 = 36.0;
    const MENU_SEP: f64 = 3.0;
    const MENU_PAD: f64 = 4.0;
}

/// A row of the mic menu: Mute, the separator, a device (index in
/// `Session::mics`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuRow {
    Mute,
    Sep,
    Mic(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    Pause,
    Stop,
    Discard,
    Mic,
    System,
}
const BUTTONS: [Btn; 5] = [Btn::Pause, Btn::Stop, Btn::Discard, Btn::Mic, Btn::System];

#[derive(PartialEq, Eq)]
enum Phase {
    Countdown(u32),
    Starting,
    Recording,
    Stopping,
}

struct Session {
    region: Rect,
    monitor: Monitor,
    api: Option<(Option<String>, String)>,
    out: PathBuf,
    countdown: HWND,
    bar: HWND,
    phase: Phase,
    rec: Option<Recording>,
    hover: Option<Btn>,
    pressed: Option<Btn>,
    mic_on: bool,
    sys_on: bool,
    /// Saved mic choice (endpoint id; None is the default device).
    mic_device: Option<String>,
    /// Capture devices, the default first; more than one shows the
    /// dropdown. Re-read when `mic_generation` moves and when the menu
    /// opens.
    mics: Vec<super::audio::Mic>,
    mic_gen: u64,
    /// The open mic menu window, and the row under the pointer.
    menu: HWND,
    menu_hover: Option<usize>,
    discard: bool,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
}

thread_local! {
    static S: RefCell<Option<Session>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    S.with(|s| s.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

fn register() {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

fn unique(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    (1..)
        .map(|i| dir.join(format!("{stem} ({i}).{ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

fn make_window(x: i32, y: i32, w: i32, h: i32) -> HWND {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
            w!("gravesnip recording"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        hwnd
    }
}

/// Entry point from `recorder::start`. Returns at once.
/// A countdown or recording is in progress (resident thread).
pub fn active() -> bool {
    S.with(|s| s.try_borrow().map(|b| b.is_some()).unwrap_or(true))
}

pub fn begin(
    region: Rect,
    monitor: Monitor,
    api: Option<(Option<String>, String)>,
    audio: Option<crate::recorder::AudioChoice>,
) {
    if S.with(|s| s.borrow().is_some()) {
        crate::metrics::note("recording_ignored", "already recording");
        return;
    }
    register();
    let settings = crate::app::settings();
    let dir = if settings.auto_save_recordings {
        crate::app::recordings_dir(&settings)
    } else {
        crate::app::data_dir().join("temp")
    };
    let _ = std::fs::create_dir_all(&dir);
    let out = unique(&dir, &crate::app::timestamp_name("Screen Recording", "mp4"));
    let (Ok(d2d), Ok(dwrite)) = (
        unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) },
        unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) },
    ) else {
        return;
    };
    let size = to_px(Bar::COUNTDOWN, monitor.dpi);
    let cx = (region.left + region.right) / 2 - size / 2;
    let cy = (region.top + region.bottom) / 2 - size / 2;
    let countdown = make_window(cx, cy, size, size);
    S.with(|s| {
        *s.borrow_mut() = Some(Session {
            region,
            monitor,
            api,
            out,
            countdown,
            bar: HWND::default(),
            phase: Phase::Countdown(COUNTDOWN_FROM),
            rec: None,
            hover: None,
            pressed: None,
            mic_on: audio.as_ref().map_or(settings.mic_on_by_default, |a| a.mic),
            sys_on: audio
                .as_ref()
                .map_or(settings.system_audio_on_by_default, |a| a.system),
            mic_device: audio.map_or(settings.recording.mic_device.clone(), |a| a.mic_device),
            mic_gen: super::audio::mic_generation(),
            mics: super::audio::list_mics(),
            menu: HWND::default(),
            menu_hover: None,
            discard: false,
            d2d,
            dwrite,
        })
    });
    unsafe {
        let _ = ShowWindow(countdown, SW_SHOWNOACTIVATE);
        let _ = SetTimer(Some(countdown), TIMER_COUNT, 1000, None);
    }
    repaint_countdown();
}

// ---------------------------------------------------------------------------
// Drawing

fn color(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 0xFF) as f32 / 255.0,
        g: ((c >> 8) & 0xFF) as f32 / 255.0,
        b: (c & 0xFF) as f32 / 255.0,
        a,
    }
}

/// Renders into a premultiplied DIB with `draw` and pushes it to the
/// layered window.
fn present(
    hwnd: HWND,
    name: &str,
    d2d: &ID2D1Factory,
    w: i32,
    h: i32,
    draw: impl FnOnce(&ID2D1RenderTarget),
) {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            return;
        };
        let old = SelectObject(mem, bmp.into());
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        if let Ok(rt) = d2d.CreateDCRenderTarget(&props) {
            let rc = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            if rt.BindDC(mem, &rc).is_ok() {
                rt.BeginDraw();
                rt.Clear(Some(&color(0, 0.0)));
                draw(&rt.clone().into());
                let _ = rt.EndDraw(None, None);
            }
        }
        snapshot(name, bits as *const u8, w, h);
        let mut wr = RECT::default();
        let _ = GetWindowRect(hwnd, &mut wr);
        let pos = POINT {
            x: wr.left,
            y: wr.top,
        };
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            hwnd,
            Some(screen),
            Some(&pos),
            Some(&size),
            Some(mem),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
}

struct Font<'a> {
    family: &'a str,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
}

thread_local! {
    static SNAPSHOTS: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Test hook: save every rendered countdown/bar image as PNG over grey.
pub(super) fn test_snapshots(dir: Option<PathBuf>) {
    SNAPSHOTS.with(|s| *s.borrow_mut() = dir);
}

fn snapshot(name: &str, bits: *const u8, w: i32, h: i32) {
    let Some(dir) = SNAPSHOTS.with(|s| s.borrow().clone()) else {
        return;
    };
    let src = unsafe { std::slice::from_raw_parts(bits, (w * h * 4) as usize) };
    let mut px = vec![0u8; src.len()];
    for (o, i) in px
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.as_chunks::<4>().0)
    {
        let a = i[3] as u32;
        let over = |v: u8| (v as u32 + (255 - a) * 0x80 / 255).min(255) as u8;
        *o = [over(i[0]), over(i[1]), over(i[2]), 255];
    }
    let f = crate::capture::Frame {
        width: w as u32,
        height: h as u32,
        stride: w as u32 * 4,
        bgra: px,
    };
    let _ = crate::imaging::save(&f, &dir.join(format!("{name}.png")));
}

fn text(
    rt: &ID2D1RenderTarget,
    dw: &IDWriteFactory,
    s: &str,
    font: Font,
    r: D2D_RECT_F,
    c: D2D1_COLOR_F,
) {
    let Font {
        family,
        size,
        weight,
    } = font;
    unsafe {
        let Ok(fmt) = dw.CreateTextFormat(
            &HSTRING::from(family),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        ) else {
            return;
        };
        let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let Ok(b) = rt.CreateSolidColorBrush(&c, None) else {
            return;
        };
        let t: Vec<u16> = s.encode_utf16().collect();
        rt.DrawText(
            &t,
            &fmt,
            &r,
            &b,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

/// The countdown square: white digit on a dark rounded square.
fn paint_countdown(rt: &ID2D1RenderTarget, dw: &IDWriteFactory, n: u32, size: f32, dpi: u32) {
    unsafe {
        let r = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: size,
            bottom: size,
        };
        let rad = to_px(24.0, dpi) as f32;
        if let Ok(b) = rt.CreateSolidColorBrush(&color(0x202020, 0.85), None) {
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: rad,
                    radiusY: rad,
                },
                &b,
            );
        }
    }
    text(
        rt,
        dw,
        &n.to_string(),
        Font {
            family: "Segoe UI Variable Display",
            size: size * 0.6,
            weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
        },
        D2D_RECT_F {
            left: 0.0,
            top: -size * 0.04,
            right: size,
            bottom: size,
        },
        color(0xFFFFFF, 1.0),
    );
}

struct BarView<'a> {
    elapsed: u64,
    paused: bool,
    starting: bool,
    mic: bool,
    sys: bool,
    multi_mic: bool,
    hover: Option<Btn>,
    pressed: Option<Btn>,
    dw: &'a IDWriteFactory,
}

/// Bar geometry in physical pixels: total size and each button's rect.
/// `multi_mic`: the mic button is the wider dropdown.
fn bar_layout(dpi: u32, multi_mic: bool) -> (i32, i32, Vec<(Btn, Rect)>) {
    let p = |v: f64| to_px(v, dpi);
    let (pad, b, gap) = (p(Bar::PAD), p(Bar::BUTTON), p(Bar::GAP));
    let h = p(Bar::HEIGHT);
    let top = (h - b) / 2;
    let mut x = pad + p(Bar::TIME_W);
    let mut v = Vec::new();
    for (i, btn) in BUTTONS.iter().enumerate() {
        if i == 3 {
            x += p(Bar::SEP);
        }
        let w = if *btn == Btn::Mic && multi_mic {
            p(Bar::MIC_MULTI)
        } else {
            b
        };
        v.push((*btn, Rect::xywh(x, top, w, b)));
        x += w + gap;
    }
    (x - gap + pad, h, v)
}

fn multi_mic(s: &Session) -> bool {
    s.mics.len() > 1
}

/// The control bar. Everything visual about it is here.
fn paint_bar(rt: &ID2D1RenderTarget, v: &BarView, dpi: u32) {
    let (w, h, buttons) = bar_layout(dpi, v.multi_mic);
    let dark = crate::theme::is_dark();
    let (bg, stroke, fg, hover, press) = if dark {
        (0x2C2C2C, 0x3D3D3D, 0xFFFFFF, 0x383838, 0x323232)
    } else {
        (0xF9F9F9, 0xE5E5E5, 0x1A1A1A, 0xEDEDED, 0xE3E3E3)
    };
    let p = |x: f64| to_px(x, dpi) as f32;
    unsafe {
        let rad = p(Bar::RADIUS);
        let r = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w as f32 - 0.5,
                bottom: h as f32 - 0.5,
            },
            radiusX: rad,
            radiusY: rad,
        };
        if let Ok(b) = rt.CreateSolidColorBrush(&color(bg, 0.98), None) {
            rt.FillRoundedRectangle(&r, &b);
        }
        if let Ok(b) = rt.CreateSolidColorBrush(&color(stroke, 1.0), None) {
            rt.DrawRoundedRectangle(&r, &b, 1.0, None);
        }
        // Recording dot and elapsed time.
        let dot = if v.paused || v.starting {
            0x9A9A9A
        } else {
            0xE81123
        };
        if let Ok(b) = rt.CreateSolidColorBrush(&color(dot, 1.0), None) {
            let c = windows_numerics::Vector2::new(p(Bar::PAD + 10.0), h as f32 / 2.0);
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: c,
                    radiusX: p(4.0),
                    radiusY: p(4.0),
                },
                &b,
            );
        }
        let secs = v.elapsed;
        let t = format!("{:02}:{:02}", secs / 60, secs % 60);
        let tr = D2D_RECT_F {
            left: p(Bar::PAD + 18.0),
            top: 0.0,
            right: p(Bar::PAD + Bar::TIME_W),
            bottom: h as f32,
        };
        text(
            rt,
            v.dw,
            &t,
            Font {
                family: "Segoe UI Variable Text",
                size: p(14.0),
                weight: DWRITE_FONT_WEIGHT_SEMI_BOLD,
            },
            tr,
            color(fg, 1.0),
        );
        // Separator between transport and audio toggles.
        if let (Some((_, a)), Ok(b)) = (
            buttons.get(3),
            rt.CreateSolidColorBrush(&color(stroke, 1.0), None),
        ) {
            let x = a.left as f32 - p(Bar::SEP) / 2.0 - p(Bar::GAP) / 2.0;
            rt.DrawLine(
                windows_numerics::Vector2::new(x, p(12.0)),
                windows_numerics::Vector2::new(x, h as f32 - p(12.0)),
                &b,
                1.0,
                None,
            );
        }
        for (btn, br) in &buttons {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: br.left as f32,
                    top: br.top as f32,
                    right: br.right as f32,
                    bottom: br.bottom as f32,
                },
                radiusX: p(4.0),
                radiusY: p(4.0),
            };
            // The dropdown is a default-style Button in the original
            // (MultiMicrophoneToggleButton, corner radius 3): hover is
            // ControlFillColorSecondary, pressed ControlFillColorTertiary
            // with TextFillColorSecondary text.
            let dropdown = *btn == Btn::Mic && v.multi_mic;
            let is_pressed = v.pressed == Some(*btn);
            let fill = match (dropdown, is_pressed, v.hover == Some(*btn)) {
                (true, true, _) if dark => Some(color(0xFFFFFF, 0.031)),
                (true, true, _) => Some(color(0xF9F9F9, 0.302)),
                (true, false, true) if dark => Some(color(0xFFFFFF, 0.082)),
                (true, false, true) => Some(color(0xF9F9F9, 0.502)),
                (false, true, _) => Some(color(press, 1.0)),
                (false, false, true) => Some(color(hover, 1.0)),
                _ => None,
            };
            let rr = if dropdown {
                D2D1_ROUNDED_RECT {
                    radiusX: p(3.0),
                    radiusY: p(3.0),
                    ..rr
                }
            } else {
                rr
            };
            if let Some(f) = fill {
                if let Ok(b) = rt.CreateSolidColorBrush(&f, None) {
                    rt.FillRoundedRectangle(&rr, &b);
                }
            }
            let (glyph, off) = match btn {
                Btn::Pause => (if v.paused { GLYPH_PLAY } else { GLYPH_PAUSE }, false),
                Btn::Stop => (GLYPH_STOP, false),
                Btn::Discard => (GLYPH_DELETE, false),
                Btn::Mic => (GLYPH_MIC, !v.mic),
                Btn::System => (GLYPH_VOLUME, !v.sys),
            };
            let c = if v.starting {
                color(fg, 0.4)
            } else if dropdown && is_pressed {
                if dark {
                    color(0xFFFFFF, 0.773)
                } else {
                    color(0x000000, 0.62)
                }
            } else if *btn == Btn::Stop {
                color(0xE81123, 1.0)
            } else {
                color(fg, if off { 0.55 } else { 1.0 })
            };
            // The dropdown: glyph and an 8 px chevron 8 apart, centred.
            let mut gr = rr.rect;
            if *btn == Btn::Mic && v.multi_mic {
                let left = (gr.left + gr.right - p(32.0)) / 2.0;
                let ch = D2D_RECT_F {
                    left: left + p(24.0),
                    right: left + p(32.0),
                    ..gr
                };
                text(
                    rt,
                    v.dw,
                    GLYPH_CHEVRON_SMALL,
                    Font {
                        family: crate::glyphs::font_family(),
                        size: p(8.0),
                        weight: DWRITE_FONT_WEIGHT_NORMAL,
                    },
                    ch,
                    c,
                );
                gr = D2D_RECT_F {
                    left,
                    right: left + p(16.0),
                    ..gr
                };
            }
            text(
                rt,
                v.dw,
                glyph,
                Font {
                    family: crate::glyphs::font_family(),
                    size: p(Bar::GLYPH),
                    weight: DWRITE_FONT_WEIGHT_NORMAL,
                },
                gr,
                c,
            );
            if off {
                // Slash across a muted source.
                if let Ok(b) = rt.CreateSolidColorBrush(&color(fg, 0.9), None) {
                    // Over the glyph only (the dropdown's is left of centre).
                    let cxm = (gr.left + gr.right) / 2.0;
                    let half = p(Bar::BUTTON) / 2.0;
                    let g = D2D_RECT_F {
                        left: cxm - half,
                        right: cxm + half,
                        ..rr.rect
                    };
                    let i = p(9.0);
                    rt.DrawLine(
                        windows_numerics::Vector2::new(g.left + i, g.top + i),
                        windows_numerics::Vector2::new(g.right - i, g.bottom - i),
                        &b,
                        p(1.5),
                        None,
                    );
                }
            }
        }
    }
}

fn repaint_countdown() {
    with(|s| {
        if let Phase::Countdown(n) = s.phase {
            let size = to_px(Bar::COUNTDOWN, s.monitor.dpi);
            let dpi = s.monitor.dpi;
            let dw = s.dwrite.clone();
            present(
                s.countdown,
                &format!("countdown-{n}"),
                &s.d2d,
                size,
                size,
                |rt| paint_countdown(rt, &dw, n, size as f32, dpi),
            );
        }
    });
}

fn repaint_bar() {
    with(|s| {
        if s.bar.is_invalid() {
            return;
        }
        let dpi = s.monitor.dpi;
        let (w, h, _) = bar_layout(dpi, multi_mic(s));
        // A mic that could not be opened shows as off.
        let mic_failed = s.rec.as_ref().is_some_and(|r| r.mic_failed());
        let view = BarView {
            elapsed: s.rec.as_ref().map(|r| r.elapsed().as_secs()).unwrap_or(0),
            paused: s.rec.as_ref().is_some_and(|r| r.is_paused()),
            starting: s.phase != Phase::Recording,
            mic: s.mic_on && !mic_failed,
            sys: s.sys_on,
            multi_mic: multi_mic(s),
            hover: s.hover,
            pressed: s.pressed,
            dw: &s.dwrite,
        };
        let state = if view.starting {
            "inactive"
        } else if view.paused {
            "paused"
        } else {
            "recording"
        };
        present(s.bar, &format!("bar-{dpi}-{state}"), &s.d2d, w, h, |rt| {
            paint_bar(rt, &view, dpi)
        });
    });
}

// ---------------------------------------------------------------------------
// Flow

fn countdown_tick() {
    let next = with(|s| match s.phase {
        Phase::Countdown(n) if n > 1 => {
            s.phase = Phase::Countdown(n - 1);
            false
        }
        Phase::Countdown(_) => true,
        _ => false,
    })
    .unwrap_or(false);
    if next {
        start_recording();
    } else {
        repaint_countdown();
    }
}

fn start_recording() {
    let Some(args) = with(|s| {
        unsafe {
            let _ = KillTimer(Some(s.countdown), TIMER_COUNT);
            let _ = DestroyWindow(s.countdown);
        }
        s.countdown = HWND::default();
        s.phase = Phase::Starting;
        // Bar above the region if it fits on the monitor, else inside it.
        let (w, h, _) = bar_layout(s.monitor.dpi, multi_mic(s));
        let m = to_px(Bar::MARGIN, s.monitor.dpi);
        let mon = &s.monitor.rect;
        let x = ((s.region.left + s.region.right) / 2 - w / 2)
            .clamp(mon.left, (mon.right - w).max(mon.left));
        let y = if s.region.top - h - m >= mon.top {
            s.region.top - h - m
        } else {
            s.region.top + m
        };
        s.bar = make_window(x, y, w, h);
        unsafe {
            let _ = ShowWindow(s.bar, SW_SHOWNOACTIVATE);
            let _ = SetTimer(Some(s.bar), TIMER_TICK, 250, None);
        }
        let settings = crate::app::settings();
        (
            s.region,
            s.monitor.clone(),
            settings.recording,
            s.mic_on,
            s.sys_on,
            s.mic_device.clone(),
            s.out.clone(),
            s.bar.0 as isize,
        )
    }) else {
        return;
    };
    repaint_bar();
    let (region, monitor, rs, mic, sys, mic_device, out, bar) = args;
    // Encoder probing and setup take a few hundred ms; keep the resident
    // responsive.
    std::thread::spawn(move || {
        let refresh = super::testpat::refresh_rate(Some(&monitor.name));
        let hw = super::engine::encoders_available();
        let cfg = rs.resolve(
            region.width() as u32,
            region.height() as u32,
            refresh,
            |c| hw.contains(&c),
        );
        // The picked mic while it is plugged in, else the default device.
        let r = Recording::start(
            region,
            monitor,
            cfg,
            mic,
            super::audio::mic_source_id(mic_device.as_deref()),
            sys,
            rs.show_cursor,
            out,
        );
        let raw = Box::into_raw(Box::new(r));
        unsafe {
            if PostMessageW(
                Some(HWND(bar as _)),
                WM_APP_STARTED,
                WPARAM(0),
                LPARAM(raw as isize),
            )
            .is_err()
            {
                // The bar is gone; nobody can stop this recording.
                if let Ok(rec) = *Box::from_raw(raw) {
                    rec.discard();
                }
            }
        }
    });
}

fn on_started(r: windows::core::Result<Recording>) {
    let failed = with(|s| match r {
        Ok(rec) => {
            if s.discard {
                rec.discard();
                return true;
            }
            // The bar was clickable while the recording started: apply
            // what was picked or toggled meanwhile.
            let mut rec = rec;
            rec.set_mic_state(
                s.mic_on,
                super::audio::mic_source_id_in(s.mic_device.as_deref(), &s.mics),
            );
            rec.set_system_audio(s.sys_on);
            s.rec = Some(rec);
            s.phase = Phase::Recording;
            false
        }
        Err(e) => {
            crate::metrics::note("recording_failed", &format!("{e:?}"));
            true
        }
    })
    .unwrap_or(true);
    if failed {
        finish(None);
    } else {
        repaint_bar();
    }
}

fn stop(discard: bool) {
    let job = with(|s| {
        if s.phase == Phase::Stopping {
            return None;
        }
        if s.phase != Phase::Recording {
            // Still starting: remember and drop it when it arrives.
            s.discard = true;
            return None;
        }
        s.phase = Phase::Stopping;
        s.rec.take().map(|r| (r, s.bar.0 as isize))
    })
    .flatten();
    let Some((rec, bar)) = job else { return };
    unsafe {
        let _ = ShowWindow(HWND(bar as _), SW_HIDE);
    }
    std::thread::spawn(move || {
        let r: Option<windows::core::Result<(PathBuf, Stats)>> = if discard {
            rec.discard();
            None
        } else {
            Some(rec.stop_with_stats())
        };
        unsafe {
            let _ = PostMessageW(
                Some(HWND(bar as _)),
                WM_APP_STOPPED,
                WPARAM(0),
                LPARAM(Box::into_raw(Box::new(r)) as isize),
            );
        }
    });
}

fn on_stopped(r: Option<windows::core::Result<(PathBuf, Stats)>>) {
    match r {
        Some(Ok((path, st))) => {
            let mut f = vec![
                ("width", st.info.width as f64),
                ("height", st.info.height as f64),
                ("fps", st.info.fps as f64),
                ("bitrate", st.info.bitrate_bps as f64),
                ("frames", st.frames as f64),
                ("dropped_frames", st.dropped as f64),
                ("duplicated_frames", st.duplicated as f64),
                ("duration", st.duration.as_secs_f64()),
                ("hardware", st.info.hardware as i32 as f64),
                ("audio_frames", st.audio_frames as f64),
            ];
            // Per kind of audio source (a mic switched during the recording
            // has one source per device): 48 kHz frames captured, their
            // peak, and the frames that went into the file with the toggle
            // on.
            for (mic, k) in [
                (
                    true,
                    [
                        "mic_started",
                        "mic_frames",
                        "mic_peak",
                        "mic_mixed_frames",
                        "mic_sources",
                    ],
                ),
                (
                    false,
                    [
                        "system_started",
                        "system_frames",
                        "system_peak",
                        "system_mixed_frames",
                        "system_sources",
                    ],
                ),
            ] {
                let v: Vec<_> = st.sources.iter().filter(|r| r.mic == mic).collect();
                if v.is_empty() {
                    continue;
                }
                f.push((k[0], v.iter().all(|r| r.started) as i32 as f64));
                f.push((k[1], v.iter().map(|r| r.frames as f64).sum()));
                f.push((k[2], v.iter().map(|r| r.peak as f64).fold(0.0, f64::max)));
                f.push((k[3], v.iter().map(|r| r.mixed_frames as f64).sum()));
                f.push((k[4], v.len() as f64));
            }
            crate::metrics::event("recording_saved", &f);
            crate::metrics::note("recording_encoder", &st.info.encoder);
            finish(Some(path));
        }
        Some(Err(e)) => {
            crate::metrics::note("recording_failed", &format!("{e:?}"));
            finish(None);
        }
        None => {
            crate::metrics::event("recording_discarded", &[]);
            finish(None);
        }
    }
}

/// Tears the UI down. `path` is the saved MP4.
fn finish(path: Option<PathBuf>) {
    let s = S.with(|s| s.borrow_mut().take());
    let Some(s) = s else { return };
    unsafe {
        if !s.countdown.is_invalid() {
            let _ = DestroyWindow(s.countdown);
        }
        if !s.menu.is_invalid() {
            let _ = DestroyWindow(s.menu);
        }
        if !s.bar.is_invalid() {
            let _ = DestroyWindow(s.bar);
        }
    }
    // The launch API reply (s.api) is wired by the app; it gets `path`.
    on_finished(path, s.api);
}

/// Hook for the app: the saved recording (None when cancelled, discarded
/// or failed) and the launch-API call it answers, if any.
fn on_finished(path: Option<PathBuf>, api: Option<(Option<String>, String)>) -> Option<PathBuf> {
    crate::app::recording_finished(path.as_deref(), api);
    LAST.with(|l| *l.borrow_mut() = Some(path.clone()));
    path
}

thread_local! {
    static LAST: RefCell<Option<Option<PathBuf>>> = const { RefCell::new(None) };
}

/// Test hooks for `--test-record` with `SNIP_TEST_UI=1`.
pub(super) fn test_recording() -> bool {
    with(|s| s.phase == Phase::Recording).unwrap_or(false)
}
pub(super) fn test_click(name: &str) {
    let b = match name {
        "pause" => Btn::Pause,
        "stop" => Btn::Stop,
        "discard" => Btn::Discard,
        "mic" => Btn::Mic,
        _ => Btn::System,
    };
    click(b);
}
/// Posts a real click (down and up) to the bar's button, as the mouse would.
pub(super) fn test_post_click(name: &str) {
    let b = match name {
        "mic" => Btn::Mic,
        "stop" => Btn::Stop,
        _ => Btn::System,
    };
    let Some((bar, dpi, multi)) = with(|s| (s.bar, s.monitor.dpi, multi_mic(s))) else {
        return;
    };
    let (_, _, v) = bar_layout(dpi, multi);
    if let Some((_, r)) = v.iter().find(|x| x.0 == b) {
        post_click(bar, (r.left + r.right) / 2, (r.top + r.bottom) / 2);
    }
}
/// Posts a click on row `i` of the open mic menu (0 Mute, 1 separator,
/// then the devices).
pub(super) fn test_post_menu_click(i: usize) {
    let Some((menu, rows)) = with(|s| (s.menu, menu_layout(s).2)) else {
        return;
    };
    if let Some((_, r)) = rows.get(i) {
        post_click(menu, (r.left + r.right) / 2, (r.top + r.bottom) / 2);
    }
}
fn post_click(h: HWND, x: i32, y: i32) {
    let lp = LPARAM(((y as isize) << 16) | (x as isize & 0xFFFF));
    unsafe {
        let _ = PostMessageW(Some(h), WM_LBUTTONDOWN, WPARAM(1), lp);
        let _ = PostMessageW(Some(h), WM_LBUTTONUP, WPARAM(0), lp);
    }
}
pub(super) fn test_menu_open() -> bool {
    with(|s| !s.menu.is_invalid() && unsafe { IsWindow(Some(s.menu)) }.as_bool()).unwrap_or(false)
}
pub(super) fn test_starting() -> bool {
    with(|s| s.phase == Phase::Starting).unwrap_or(false)
}
/// Picks device row `i` as a click in the menu would, without the menu.
pub(super) fn test_pick(i: usize) {
    pick_row(MenuRow::Mic(i));
}
/// The endpoint id the running recording uses for its mic.
pub(super) fn test_rec_mic_id() -> Option<String> {
    with(|s| s.rec.as_ref().map(|r| r.mic_device().to_string())).flatten()
}
/// Whether the bar shows the dropdown, and the bar window's width.
pub(super) fn test_bar_shape() -> (bool, i32) {
    with(|s| {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(s.bar, &mut r);
        }
        (multi_mic(s), r.right - r.left)
    })
    .unwrap_or((false, 0))
}
pub(super) fn test_mic_state() -> (bool, Option<String>) {
    with(|s| (s.mic_on, s.mic_device.clone())).unwrap_or((false, None))
}
pub(super) fn test_result() -> Option<Option<PathBuf>> {
    LAST.with(|l| l.borrow_mut().take())
}

fn hit(x: i32, y: i32, dpi: u32) -> Option<Btn> {
    let multi = with(|s| multi_mic(s)).unwrap_or(false);
    let (_, _, v) = bar_layout(dpi, multi);
    v.into_iter()
        .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .map(|(b, _)| b)
}

fn click(b: Btn) {
    match b {
        Btn::Pause => {
            with(|s| {
                if let Some(r) = &s.rec {
                    if r.is_paused() {
                        r.resume();
                    } else {
                        r.pause();
                    }
                }
            });
        }
        Btn::Stop => stop(false),
        Btn::Discard => stop(true),
        Btn::Mic if with(|s| multi_mic(s)).unwrap_or(false) => {
            if with(|s| !s.menu.is_invalid()).unwrap_or(false) {
                close_menu();
            } else {
                open_menu();
            }
        }
        Btn::Mic => toggle_mic(),
        Btn::System => {
            with(|s| {
                s.sys_on = !s.sys_on;
                if let Some(r) = &s.rec {
                    r.set_system_audio(s.sys_on);
                }
            });
        }
    }
    repaint_bar();
}

fn toggle_mic() {
    with(|s| {
        // A mic that failed shows as off: turning it "on" retries it.
        if s.rec.as_ref().is_some_and(|r| r.mic_failed()) {
            s.mic_on = true;
        } else {
            s.mic_on = !s.mic_on;
        }
        if let Some(r) = &s.rec {
            r.set_mic(s.mic_on);
        }
    });
}

/// Re-reads the capture devices when they may have changed (`force`: in
/// any case). The open menu closes if the list changed, since its rows
/// index the old one; the bar is re-centred if the mic button changed
/// width. A running recording follows: a device that is back is reopened,
/// and the saved choice is recorded while present, else the default.
fn refresh_mics(force: bool) {
    let gen = super::audio::mic_generation();
    let changed = with(|s| {
        if !force && gen == s.mic_gen {
            return None;
        }
        s.mic_gen = gen;
        let mics = super::audio::list_mics();
        let was_multi = multi_mic(s);
        let changed = mics != s.mics;
        s.mics = mics;
        if let Some(rec) = &mut s.rec {
            rec.set_mic_device(super::audio::mic_source_id_in(
                s.mic_device.as_deref(),
                &s.mics,
            ));
        }
        if was_multi != multi_mic(s) && !s.bar.is_invalid() {
            let dpi = s.monitor.dpi;
            let (old_w, _, _) = bar_layout(dpi, was_multi);
            let (new_w, _, _) = bar_layout(dpi, multi_mic(s));
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(s.bar, &mut r);
                let _ = SetWindowPos(
                    s.bar,
                    None,
                    r.left + (old_w - new_w) / 2,
                    r.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        Some(changed)
    })
    .flatten();
    if changed == Some(true) {
        close_menu();
        repaint_bar();
    }
}

// ---------------------------------------------------------------------------
// Mic menu: the original's MultiMicrophoneFlyout (Mute, a separator, the
// devices with the chosen one marked), in its own layered window so it is
// excluded from capture like the bar.

fn menu_rows(mics: usize) -> Vec<MenuRow> {
    let mut v = vec![MenuRow::Mute, MenuRow::Sep];
    v.extend((0..mics).map(MenuRow::Mic));
    v
}

fn menu_layout(s: &Session) -> (i32, i32, Vec<(MenuRow, Rect)>) {
    let names: Vec<String> = s.mics.iter().map(|m| m.name.clone()).collect();
    layout_menu(&s.dwrite, s.monitor.dpi, &names)
}

/// Menu size and row rects in physical pixels for these device names.
fn layout_menu(
    dw: &IDWriteFactory,
    dpi: u32,
    names: &[String],
) -> (i32, i32, Vec<(MenuRow, Rect)>) {
    let p = |v: f64| to_px(v, dpi);
    let widest = std::iter::once(crate::strings::tr(crate::strings::S::OvMute).to_string())
        .chain(names.iter().cloned())
        .map(|t| measure(dw, &t, p(14.0) as f32))
        .fold(0f32, f32::max);
    let w = p((12.0 + 28.0 + 24.0 + widest as f64 * 96.0 / dpi as f64).max(120.0));
    let pad = p(Bar::MENU_PAD);
    let mut y = pad;
    let mut rows = Vec::new();
    for r in menu_rows(names.len()) {
        let h = if r == MenuRow::Sep {
            p(Bar::MENU_SEP)
        } else {
            p(Bar::MENU_ROW)
        };
        rows.push((r, Rect::xywh(pad, y, w - 2 * pad, h)));
        y += h;
    }
    (w, y + pad, rows)
}

fn measure(dw: &IDWriteFactory, s: &str, size: f32) -> f32 {
    unsafe {
        let Ok(fmt) = dw.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        ) else {
            return 0.0;
        };
        let t: Vec<u16> = s.encode_utf16().collect();
        let Ok(l) = dw.CreateTextLayout(&t, &fmt, 10_000.0, 1_000.0) else {
            return 0.0;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        if l.GetMetrics(&mut m).is_ok() {
            m.widthIncludingTrailingWhitespace
        } else {
            0.0
        }
    }
}

/// The device the menu marks: the saved choice while present, else the
/// default device.
fn picked(s: &Session) -> Option<usize> {
    let m = super::audio::resolve_mic(s.mic_device.as_deref(), &s.mics)?;
    s.mics.iter().position(|x| x.id == m.id)
}

fn open_menu() {
    // Listed afresh each time, like the original's flyout Opening handler.
    refresh_mics(true);
    let made = with(|s| {
        if s.bar.is_invalid() || !s.menu.is_invalid() || !multi_mic(s) {
            return false;
        }
        let dpi = s.monitor.dpi;
        let (_, bh, buttons) = bar_layout(dpi, multi_mic(s));
        let Some((_, mic)) = buttons.iter().find(|b| b.0 == Btn::Mic) else {
            return false;
        };
        let (w, h, _) = menu_layout(s);
        let mut br = RECT::default();
        unsafe {
            let _ = GetWindowRect(s.bar, &mut br);
        }
        let gap = to_px(4.0, dpi);
        let mon = &s.monitor.rect;
        let x = (br.left + mic.left).clamp(mon.left, (mon.right - w).max(mon.left));
        let y = if br.top + bh + gap + h <= mon.bottom {
            br.top + bh + gap
        } else {
            br.top - gap - h
        };
        s.menu = make_window(x, y, w, h);
        s.menu_hover = None;
        unsafe {
            let _ = ShowWindow(s.menu, SW_SHOWNOACTIVATE);
            // The bar never takes the foreground, so mouse capture would
            // not see clicks on other apps: watch the buttons instead.
            SetTimer(Some(s.menu), MENU_TIMER, 50, None);
        }
        true
    })
    .unwrap_or(false);
    if made {
        repaint_menu();
        repaint_bar();
    }
}

fn close_menu() {
    let h = with(|s| {
        let h = s.menu;
        s.menu = HWND::default();
        s.menu_hover = None;
        h
    })
    .unwrap_or_default();
    if !h.is_invalid() {
        unsafe {
            let _ = DestroyWindow(h);
        }
        repaint_bar();
    }
}

fn pick_row(r: MenuRow) {
    match r {
        MenuRow::Mute => toggle_mic(),
        MenuRow::Sep => return,
        MenuRow::Mic(i) => {
            let picked = with(|s| {
                let m = s.mics.get(i)?.clone();
                s.mic_device = Some(m.id.clone());
                // Picking a device means recording from it. The same
                // device again reopens it if it had failed.
                s.mic_on = true;
                let live = s.rec.is_some();
                let id = super::audio::mic_source_id_in(Some(&m.id), &s.mics);
                if let Some(rec) = &mut s.rec {
                    rec.set_mic_state(true, id);
                }
                Some((m.id, live))
            })
            .flatten();
            if let Some((id, live)) = picked {
                // Remembered for the next recording too.
                crate::app::update_settings(|s| s.recording.mic_device = Some(id));
                crate::metrics::record(
                    "recording_mic_switched",
                    serde_json::json!({ "during_recording": live }),
                );
            }
        }
    }
    close_menu();
}

fn repaint_menu() {
    with(|s| {
        if s.menu.is_invalid() {
            return;
        }
        let dpi = s.monitor.dpi;
        let (w, h, rows) = menu_layout(s);
        let names: Vec<String> = s.mics.iter().map(|m| m.name.clone()).collect();
        // A mic that failed shows as off on the bar, so Mute shows checked.
        let mic_on = s.mic_on && !s.rec.as_ref().is_some_and(|r| r.mic_failed());
        let pick = picked(s);
        let hover = s.menu_hover;
        let dw = s.dwrite.clone();
        present(s.menu, "mic-menu", &s.d2d, w, h, |rt| {
            paint_menu(rt, &dw, dpi, w, h, &rows, &names, mic_on, pick, hover)
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_menu(
    rt: &ID2D1RenderTarget,
    dw: &IDWriteFactory,
    dpi: u32,
    w: i32,
    h: i32,
    rows: &[(MenuRow, Rect)],
    names: &[String],
    mic_on: bool,
    pick: Option<usize>,
    hover: Option<usize>,
) {
    let dark = crate::theme::is_dark();
    let (bg, stroke, fg, hl) = if dark {
        (0x2C2C2C, 0x3D3D3D, 0xFFFFFF, 0x383838)
    } else {
        (0xF9F9F9, 0xE5E5E5, 0x1A1A1A, 0xEDEDED)
    };
    let p = |x: f64| to_px(x, dpi) as f32;
    let rf = |r: &Rect| D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    };
    unsafe {
        let outer = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: w as f32 - 0.5,
                bottom: h as f32 - 0.5,
            },
            radiusX: p(8.0),
            radiusY: p(8.0),
        };
        if let Ok(b) = rt.CreateSolidColorBrush(&color(bg, 0.98), None) {
            rt.FillRoundedRectangle(&outer, &b);
        }
        if let Ok(b) = rt.CreateSolidColorBrush(&color(stroke, 1.0), None) {
            rt.DrawRoundedRectangle(&outer, &b, 1.0, None);
        }
        let left_text = |r: &Rect, s: &str, x: f32| {
            let Ok(fmt) = dw.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                p(14.0),
                w!(""),
            ) else {
                return;
            };
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if let Ok(b) = rt.CreateSolidColorBrush(&color(fg, 1.0), None) {
                let t: Vec<u16> = s.encode_utf16().collect();
                let mut rr = rf(r);
                rr.left = x;
                rt.DrawText(
                    &t,
                    &fmt,
                    &rr,
                    &b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        };
        for (i, (row, r)) in rows.iter().enumerate() {
            let fr = rf(r);
            if *row == MenuRow::Sep {
                if let Ok(b) = rt.CreateSolidColorBrush(&color(stroke, 1.0), None) {
                    let y = ((r.top + r.bottom) / 2) as f32 + 0.5;
                    rt.DrawLine(
                        windows_numerics::Vector2::new(1.0, y),
                        windows_numerics::Vector2::new(w as f32 - 1.0, y),
                        &b,
                        1.0,
                        None,
                    );
                }
                continue;
            }
            if hover == Some(i) {
                if let Ok(b) = rt.CreateSolidColorBrush(&color(hl, 1.0), None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: fr,
                            radiusX: p(4.0),
                            radiusY: p(4.0),
                        },
                        &b,
                    );
                }
            }
            // WinUI 2.8 templates, inside the item's 11 px padding: the
            // ToggleMenuFlyoutItem's check is E73E at 12 px with 12 after
            // it; the RadioMenuFlyoutItem's bullet is E915 at 12 px with 16
            // after it, TextFillColorSecondary (primary on hover).
            let glyph = |g: &str, c: D2D1_COLOR_F| {
                text(
                    rt,
                    dw,
                    g,
                    Font {
                        family: crate::glyphs::font_family(),
                        size: p(12.0),
                        weight: DWRITE_FONT_WEIGHT_NORMAL,
                    },
                    D2D_RECT_F {
                        left: fr.left + p(11.0),
                        right: fr.left + p(23.0),
                        ..fr
                    },
                    c,
                );
            };
            match row {
                MenuRow::Mute => {
                    if !mic_on {
                        glyph(GLYPH_CHECK, color(fg, 1.0));
                    }
                    left_text(
                        r,
                        crate::strings::tr(crate::strings::S::OvMute),
                        fr.left + p(35.0),
                    );
                }
                MenuRow::Mic(k) => {
                    if pick == Some(*k) {
                        let c = if hover == Some(i) {
                            color(fg, 1.0)
                        } else if dark {
                            color(0xFFFFFF, 0.773)
                        } else {
                            color(0x000000, 0.62)
                        };
                        glyph(GLYPH_RADIO_BULLET, c);
                    }
                    left_text(r, &names[*k], fr.left + p(39.0));
                }
                MenuRow::Sep => {}
            }
        }
    }
}

fn menu_hit(x: i32, y: i32) -> Option<(usize, MenuRow)> {
    with(|s| {
        let (_, _, rows) = menu_layout(s);
        rows.iter()
            .enumerate()
            .find(|(_, (r, rc))| {
                *r != MenuRow::Sep && x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
            })
            .map(|(i, (r, _))| (i, *r))
    })
    .flatten()
}

unsafe fn menu_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp);
            let h = menu_hit(x, y).map(|h| h.0);
            if with(|s| std::mem::replace(&mut s.menu_hover, h) != h).unwrap_or(false) {
                repaint_menu();
            }
            LRESULT(0)
        }
        WM_TIMER if wp.0 == MENU_TIMER => {
            // A press outside the menu and the bar (another app, the
            // desktop) closes it, like a flyout's light dismiss.
            let down = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0
                || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0;
            if down {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let bar = with(|s| s.bar).unwrap_or_default();
                let inside = |h: HWND| {
                    let mut r = RECT::default();
                    !h.is_invalid()
                        && GetWindowRect(h, &mut r).is_ok()
                        && pt.x >= r.left
                        && pt.x < r.right
                        && pt.y >= r.top
                        && pt.y < r.bottom
                };
                if !inside(hwnd) && !inside(bar) {
                    close_menu();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = xy(lp);
            if let Some((_, row)) = menu_hit(x, y) {
                pick_row(row);
                repaint_bar();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn xy(lp: LPARAM) -> (i32, i32) {
    (
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if !hwnd.is_invalid() && with(|s| s.menu == hwnd).unwrap_or(false) {
        return menu_proc(hwnd, msg, wp, lp);
    }
    let dpi = with(|s| s.monitor.dpi).unwrap_or(96);
    // The countdown square shares this window procedure, but the bar's
    // button layout means nothing there: a click on the countdown must not
    // reach Stop or Delete and throw the recording away.
    if matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP)
        && !with(|s| s.bar == hwnd).unwrap_or(false)
    {
        return LRESULT(0);
    }
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            // Buttons are clickable; the rest of the bar drags it.
            let d = DefWindowProcW(hwnd, msg, wp, lp);
            let is_bar = with(|s| s.bar == hwnd).unwrap_or(false);
            if d.0 as u32 == HTCLIENT && is_bar {
                let (sx, sy) = xy(lp);
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                if hit(sx - r.left, sy - r.top, dpi).is_none() {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            d
        }
        WM_TIMER => {
            if wp.0 == TIMER_COUNT {
                countdown_tick();
            } else if wp.0 == TIMER_TICK {
                refresh_mics(false);
                repaint_bar();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp);
            let h = hit(x, y, dpi);
            let changed = with(|s| {
                let c = s.hover != h;
                s.hover = h;
                c
            })
            .unwrap_or(false);
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            if changed {
                repaint_bar();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with(|s| {
                s.hover = None;
                s.pressed = None;
            });
            repaint_bar();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = xy(lp);
            let h = hit(x, y, dpi);
            with(|s| s.pressed = h);
            let _ = SetCapture(hwnd);
            repaint_bar();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let (x, y) = xy(lp);
            let h = hit(x, y, dpi);
            let p = with(|s| s.pressed.take()).flatten();
            match (p, h) {
                (Some(a), Some(b)) if a == b => click(a),
                _ => repaint_bar(),
            }
            LRESULT(0)
        }
        WM_APP_STARTED => {
            let b = Box::from_raw(lp.0 as *mut windows::core::Result<Recording>);
            on_started(*b);
            LRESULT(0)
        }
        WM_APP_STOPPED => {
            let b = Box::from_raw(lp.0 as *mut Option<windows::core::Result<(PathBuf, Stats)>>);
            on_stopped(*b);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            with(|s| s.monitor.dpi = (wp.0 & 0xFFFF) as u32);
            repaint_bar();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bar with the mic dropdown and its open menu render (offscreen,
    /// no window): rows Mute, a 3 px separator, then each device; the
    /// picked device has the accent mark. Set GRAVESNIP_TEST_BAR_PNG=<dir>
    /// to keep the PNGs.
    #[test]
    fn mic_dropdown_and_menu_render() {
        let dir = std::env::var_os("GRAVESNIP_TEST_BAR_PNG")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join(format!("gs-bar-{}", std::process::id())));
        std::fs::create_dir_all(&dir).unwrap();
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        test_snapshots(Some(dir.clone()));
        let d2d =
            unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
                .unwrap();
        let dw =
            unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) }.unwrap();
        let names = vec![
            "Microphone (A)".to_string(),
            "Headset Microphone (B)".to_string(),
        ];
        let (w, h, rows) = layout_menu(&dw, 96, &names);
        let kinds: Vec<MenuRow> = rows.iter().map(|r| r.0).collect();
        assert_eq!(
            kinds,
            [
                MenuRow::Mute,
                MenuRow::Sep,
                MenuRow::Mic(0),
                MenuRow::Mic(1)
            ]
        );
        assert_eq!(rows[1].1.height(), 3);
        assert_eq!(rows[2].1.height(), 36);
        assert_eq!(h, 4 + 36 + 3 + 36 + 36 + 4);
        present(HWND::default(), "test-mic-menu", &d2d, w, h, |rt| {
            paint_menu(rt, &dw, 96, w, h, &rows, &names, true, Some(1), None)
        });
        let (bw, bh, buttons) = bar_layout(96, true);
        let mic = buttons.iter().find(|b| b.0 == Btn::Mic).unwrap().1;
        assert_eq!(mic.width(), to_px(Bar::MIC_MULTI, 96));
        let view = BarView {
            elapsed: 0,
            paused: false,
            starting: false,
            mic: true,
            sys: false,
            multi_mic: true,
            hover: None,
            pressed: None,
            dw: &dw,
        };
        present(HWND::default(), "test-bar", &d2d, bw, bh, |rt| {
            paint_bar(rt, &view, 96)
        });
        let hover = BarView {
            hover: Some(Btn::Mic),
            ..view
        };
        present(HWND::default(), "test-bar-hover", &d2d, bw, bh, |rt| {
            paint_bar(rt, &hover, 96)
        });
        // Muted (Mute checked), hovering the chosen device.
        present(HWND::default(), "test-mic-menu-hover", &d2d, w, h, |rt| {
            paint_menu(rt, &dw, 96, w, h, &rows, &names, false, Some(1), Some(3))
        });
        test_snapshots(None);
        for n in [
            "test-mic-menu.png",
            "test-bar.png",
            "test-bar-hover.png",
            "test-mic-menu-hover.png",
        ] {
            assert!(dir.join(n).exists(), "{n}");
        }
        if std::env::var_os("GRAVESNIP_TEST_BAR_PNG").is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
