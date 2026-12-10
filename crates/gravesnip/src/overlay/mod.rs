//! Capture overlay: one borderless topmost window per monitor showing the
//! frozen frame, dimmed, with the selection cut out and the mode toolbar.
//!
//! All state lives on the UI thread in `STATE`. The overlay never blocks:
//! when the user finishes, the outcome is stored and WM_APP_OVERLAY_DONE is
//! posted to the resident window, which handles clipboard, toast and save.
//!
//! With quick markup on (the accent toggle after the mode dropdown, or
//! Ctrl+E), releasing the mouse does not capture: the selection stays
//! editable, a floating bar appears under it and the user draws on it.
//! Capture (or Enter) puts the selection with the ink flattened in on the
//! clipboard through the same path as a plain snip.

#[allow(dead_code)]
mod acrylic;
mod anim;
#[allow(dead_code)]
mod color;
#[allow(dead_code)]
mod draw;
#[allow(dead_code)]
mod ink;
mod keys;
#[allow(dead_code)]
pub mod layout;
#[allow(dead_code)]
mod prefs;
pub mod save;
pub mod share;
#[allow(dead_code)]
mod style;
#[allow(dead_code)]
mod textsel;

use crate::capture::{Frame, Monitor};
use crate::design::Overlay as D;
use crate::glyphs;
use crate::strings::{tr, S};
use draw::{rf, Ctx, Look};
use gravesnip_core::geometry::{self, Grip, Point, Rect};
use gravesnip_core::uri::{Mode, ModeSet};
use ink::{Align, ShapeKind, Stroke, TextStyle, Tool as InkTool};
use layout::Id;
use std::cell::RefCell;
use windows::core::{w, PCWSTR};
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
const TIMER_TOAST: usize = 8;
/// Hover delay before a button's tooltip shows.
const TIMER_HINT: usize = 9;
/// While the recording bar shows: re-list mics when the devices changed.
const TIMER_MICS: usize = 10;
/// Text extractor: the OCR worker finished scan `wparam`.
const WM_APP_OCR: u32 = WM_APP + 78;
/// Test hook: renders every overlay window offscreen into
/// `$GRAVESNIP_TEST_DUMP/state-<wparam>-<monitor>.png`.
pub const WM_APP_TEST_DUMP: u32 = WM_APP + 77;

fn dump_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("GRAVESNIP_TEST_DUMP").map(std::path::PathBuf::from)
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
    /// Open straight in the text extractor (the home window's Text
    /// extractor button, like the original's).
    pub text_extractor: bool,
}

/// Follow-up of an image snip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Post {
    /// Clipboard, then auto-save, notification and API reply.
    Normal,
    /// Clipboard only ("Copy only").
    CopyOnly,
    /// No clipboard; a Save As dialog ("Save to").
    SaveTo,
    /// No clipboard; the Windows share sheet ("Share").
    Share,
}

pub enum Outcome {
    Cancelled,
    /// A monitor was added, removed or rescaled while the overlay was open.
    /// The frozen frames and window rects no longer fit, so the overlay
    /// closed; `req` lets the caller open it again on a fresh capture.
    DisplayChanged {
        req: Request,
    },
    /// Image snip: the cropped frame (freeform outside area is white, like
    /// the original) and its rectangle in virtual desktop pixels.
    Image {
        frame: Frame,
        rect: Rect,
        mode: Mode,
        t_release: std::time::Instant,
        /// What happens after the clipboard (quick markup's split button).
        post: Post,
    },
    /// Recording region chosen and Start pressed, with the microphone and
    /// system audio toggles of the recording bar.
    RecordRegion {
        rect: Rect,
        monitor: Monitor,
        mic: bool,
        system: bool,
        /// Endpoint id of the mic picked in the bar's dropdown, None for
        /// the default device.
        mic_device: Option<String>,
    },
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
    /// Quick markup: drawing a stroke or shape.
    Ink,
    /// Quick markup: stroke eraser held down.
    Erase,
    /// Text extractor: selecting recognised words.
    Words,
    /// Size slider in the pen flyout.
    Slider,
}

/// Selecting an area, or marking up a chosen one (quick markup).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Select,
    Markup,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Mode(Mode),
    Shape(ShapeKind),
    Capture,
    SaveTo,
    CopyOnly,
    Format(color::Format),
    AutoCopy,
    RemoveBreaks,
    Family(&'static str),
    Size(f32),
    Align(Align),
    /// Recording bar mic dropdown: the Mute toggle, a device (index in
    /// `State::mics`), and the line between them.
    MicMute,
    Mic(usize),
    Separator,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuKind {
    Modes,
    Shapes,
    CaptureActions,
    Formats,
    TextOptions,
    Families,
    Sizes,
    Aligns,
    Mics,
}

/// A tool that replaces the capture bar: colour picker or text extractor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Aux {
    None,
    ColorPicker,
    TextExtractor,
}

/// Confirmation or error shown under the bar for a few seconds.
struct Toast {
    text: &'static str,
    kind: ToastKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ToastKind {
    Success,
    Info,
    Error,
}

struct MenuItem {
    act: Act,
    glyph: &'static str,
    label: String,
    checked: bool,
    enabled: bool,
    rect: Rect,
}

/// An open drop-down menu, in client pixels of window `win`.
impl MenuKind {
    /// The bar button the menu drops from.
    fn anchor(self) -> Id {
        match self {
            MenuKind::Modes => Id::ModeDrop,
            MenuKind::Shapes => Id::Shapes,
            MenuKind::CaptureActions => Id::CaptureMenu,
            MenuKind::Formats => Id::Format,
            MenuKind::TextOptions => Id::Options,
            MenuKind::Families => Id::FontFamily,
            MenuKind::Sizes => Id::FontSize,
            MenuKind::Aligns => Id::Align,
            MenuKind::Mics => Id::RecMic,
        }
    }
}

struct Menu {
    kind: MenuKind,
    win: usize,
    rect: Rect,
    items: Vec<MenuItem>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FlyoutKind {
    Pen,
    Highlighter,
    TextColor,
    TextBg,
}

impl FlyoutKind {
    fn anchor(self) -> Id {
        match self {
            FlyoutKind::Pen => Id::Pen,
            FlyoutKind::Highlighter => Id::Highlighter,
            FlyoutKind::TextColor => Id::TextColor,
            FlyoutKind::TextBg => Id::TextBg,
        }
    }
    fn has_slider(self) -> bool {
        matches!(self, FlyoutKind::Pen | FlyoutKind::Highlighter)
    }
}

/// Text box being typed into (quick markup text tool).
struct TextEdit {
    /// Index in `ink.strokes` of the box being edited again, if any.
    index: Option<usize>,
    /// Top-left corner, virtual px.
    at: (f32, f32),
    text: String,
    /// Caret: a byte index into `text`, on a char boundary.
    caret: usize,
    /// DPI of the monitor the box is on (font size is in DIP).
    dpi: u32,
}

/// Colour flyout of the pen, highlighter (with a size slider) or text.
struct Flyout {
    kind: FlyoutKind,
    win: usize,
    rect: Rect,
    swatches: Vec<(usize, Rect)>,
    slider: Rect,
}

/// Something under the pointer that reacts to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hot {
    Bar(Id),
    Menu(usize),
    Swatch(usize),
    Slider,
    /// "Got it" on the quick markup teaching tip.
    TipClose,
}

/// A laid out bar, in client pixels of window `win`.
struct Bar {
    win: usize,
    rect: Rect,
    radius: f64,
    acrylic: bool,
    items: Vec<(Id, Rect)>,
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
    hover: Option<Hot>,
    pressed: Option<Hot>,
    notify: HWND,
    factory: ID2D1Factory,
    fonts: draw::Fonts,
    pal: style::Palette,
    prefs: prefs::Prefs,
    phase: Phase,
    ink: ink::Ink,
    tool: InkTool,
    live: Option<Stroke>,
    menu: Option<Menu>,
    flyout: Option<Flyout>,
    /// Ctrl held, from key messages (posted test input has no key state).
    ctrl: bool,
    /// Width of the Capture part of the split button, DIP.
    capture_w: f64,
    aux: Aux,
    toast: Option<Toast>,
    /// Text extractor: recognised words of the scanned area.
    words: textsel::Words,
    /// Text extractor: generation of the scan in flight (or last done).
    ocr_gen: u64,
    ocr_busy: bool,
    /// Text extractor: word where a word selection started.
    word_anchor: Option<usize>,
    /// The quick markup teaching tip is up.
    tip: bool,
    /// Quick markup text box being typed into.
    edit: Option<TextEdit>,
    /// Button whose tooltip is showing.
    hint: Option<Id>,
    /// Bar button with keyboard focus (Tab); None is the canvas.
    focus: Option<Id>,
    /// The keyboard moved the pointer (arrow keys): draw our own crosshair.
    kbd: bool,
    /// Recording bar toggles before recording (from the settings defaults).
    rec_mic: bool,
    rec_sys: bool,
    /// Whether a microphone exists; looked up when the recording bar first
    /// shows.
    mic_ok: Option<bool>,
    /// Active capture devices, the default first (with `mic_ok`).
    mics: Vec<crate::recorder::Mic>,
    /// `recorder::mic_generation` when `mics` was read.
    mic_gen: u64,
    /// The saved mic choice (`recording.mic_device`); a device that is not
    /// plugged in shows and records as the default.
    mic_choice: Option<String>,
    /// Window mode: the window the arrow keys picked (index in `windows`).
    win_pick: Option<usize>,
    /// Keyboard focus inside an open colour flyout (a swatch or the slider).
    fly_focus: Option<Hot>,
    /// Shift held, from key messages (posted test input has no key state).
    shift: bool,
    blur: RefCell<Vec<(usize, Rect, Frame)>>,
    noise: Frame,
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
    w!("gravesnip.overlay")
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
    // Test hook: `GRAVESNIP_TEST_WINDOWS="x,y,w,h;..."` (top first) stands in
    // for the desktop's windows; a hidden test desktop has almost none.
    if let Ok(s) = std::env::var("GRAVESNIP_TEST_WINDOWS") {
        return s
            .split(';')
            .filter_map(|p| {
                let n: Vec<i32> = p.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                (n.len() == 4).then(|| (HWND::default(), Rect::xywh(n[0], n[1], n[2], n[3])))
            })
            .collect();
    }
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
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, 16).is_err()
        {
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
    let dwrite: IDWriteFactory =
        unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.expect("dwrite");
    let vrect = crate::capture::virtual_rect(&monitors);
    let windows = top_windows(&[]);
    let mut wins = Vec::new();
    for (m, f) in monitors.into_iter().zip(frames) {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class(),
                w!("gravesnip overlay"),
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
            if std::env::var_os("GRAVESNIP_TEST_CAPTURABLE").is_none() {
                let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            }
            let off: u32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &off as *const _ as _,
                4,
            );
        }
        wins.push(Win {
            hwnd,
            mon: m,
            frame: f,
            rt: None,
            bmp: None,
        });
    }
    let mode = req.mode;
    let kind = req.kind;
    let fonts = draw::Fonts::new(dwrite);
    let capture_w =
        (24.0 + fonts.measure(draw::Face::Text, 14.0, tr(S::OvCapture)).0 as f64).ceil();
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
        hover: None,
        pressed: None,
        notify,
        factory,
        fonts,
        pal: style::Palette::current(),
        prefs: prefs::load(),
        phase: Phase::Select,
        ink: ink::Ink::default(),
        tool: InkTool::Pen,
        live: None,
        menu: None,
        flyout: None,
        ctrl: false,
        capture_w,
        aux: Aux::None,
        toast: None,
        words: textsel::Words::default(),
        ocr_gen: 0,
        ocr_busy: false,
        word_anchor: None,
        tip: false,
        edit: None,
        hint: None,
        focus: None,
        kbd: false,
        win_pick: None,
        fly_focus: None,
        rec_mic: crate::app::settings().mic_on_by_default,
        rec_sys: crate::app::settings().system_audio_on_by_default,
        mic_ok: None,
        mics: Vec::new(),
        mic_gen: 0,
        mic_choice: crate::app::settings().recording.mic_device,
        shift: false,
        blur: RefCell::new(Vec::new()),
        noise: acrylic::noise_tile(),
        shown_at: std::time::Instant::now(),
        anim: None,
    };
    for w in st.wins.iter_mut() {
        create_target(&st.factory, w);
    }
    let hwnds: Vec<HWND> = st.wins.iter().map(|w| w.hwnd).collect();
    st.windows.retain(|(h, _)| !hwnds.contains(h));
    st.tip = !st.prefs.markup_tip_done
        && st.kind == Kind::Snip
        && std::env::var_os("GRAVESNIP_NO_TIPS").is_none();
    start_aux(&mut st);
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
            reset_selection(st);
            start_aux(st);
            unsafe {
                let _ = ReleaseCapture();
            }
            for w in &st.wins {
                unsafe {
                    let _ = InvalidateRect(Some(w.hwnd), None, false);
                    let _ = SetWindowPos(
                        w.hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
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

/// The tool the request starts in: the text extractor (with its hint), or
/// the capture bar.
fn start_aux(st: &mut State) {
    if st.req.text_extractor && st.kind == Kind::Snip {
        st.aux = Aux::TextExtractor;
        show_toast(st, tr(S::OvDrawRegion), ToastKind::Info);
    } else {
        st.aux = Aux::None;
        st.toast = None;
        if st.kind == Kind::Record {
            show_toast(st, tr(S::OvRecHelper), ToastKind::Info);
        }
    }
}

/// The recording bar replaces the capture bar once an area is drawn.
fn record_ready(st: &State) -> bool {
    st.kind == Kind::Record && st.aux == Aux::None && st.sel.is_some()
}

/// Start on the recording bar (or Enter): the area, its monitor and the
/// audio toggles.
fn record_outcome(st: &State) -> Option<Outcome> {
    let r = st.sel?;
    let monitor = st
        .wins
        .iter()
        .find(|w| w.mon.rect.contains(Point::new(r.left, r.top)))
        .map(|w| w.mon.clone())?;
    Some(Outcome::RecordRegion {
        rect: r,
        monitor,
        mic: st.rec_mic && st.mic_ok == Some(true),
        system: st.rec_sys,
        mic_device: picked_mic(st).filter(|m| !m.default).map(|m| m.id.clone()),
    })
}

/// The mic the dropdown shows as chosen: the saved one while present, else
/// the default device.
fn picked_mic(st: &State) -> Option<&crate::recorder::Mic> {
    crate::recorder::resolve_mic(st.mic_choice.as_deref(), &st.mics)
}

/// More than one mic: the mic button becomes a dropdown (the original's
/// MultiMicrophoneToggleButton).
fn multi_mic(st: &State) -> bool {
    st.mics.len() > 1
}

fn load_mics(st: &mut State) {
    if st.mic_ok.is_none() {
        reload_mics(st);
        // Plugging or unplugging a mic while the bar shows updates it, as
        // the original's device watchers do.
        if let Some(w) = st.wins.get(toolbar_win(st)) {
            unsafe {
                SetTimer(Some(w.hwnd), TIMER_MICS, 500, None);
            }
        }
    }
}

/// Reads the capture devices. Returns whether the list changed; an open
/// mic menu then closes, since its rows index the old list.
fn reload_mics(st: &mut State) -> bool {
    st.mic_gen = crate::recorder::mic_generation();
    let mics = crate::recorder::list_mics();
    let changed = mics != st.mics;
    st.mics = mics;
    st.mic_ok = Some(!st.mics.is_empty());
    if changed && st.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Mics) {
        st.menu = None;
    }
    changed
}

fn timer_label() -> &'static str {
    // TimerControl: hours, minutes, seconds split by U+2236 (RATIO).
    "00\u{2236}00\u{2236}00"
}

fn reset_selection(st: &mut State) {
    st.words = textsel::Words::default();
    st.word_anchor = None;
    st.ocr_busy = false;
    st.ocr_gen += 1;
    st.sel = None;
    st.drag = Drag::None;
    st.path.clear();
    st.win_pick = None;
    st.phase = Phase::Select;
    st.ink.clear();
    st.live = None;
    st.menu = None;
    st.flyout = None;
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
#[allow(dead_code)]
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
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: w.hwnd,
            pixelSize: D2D_SIZE_U {
                width: w.mon.rect.width() as u32,
                height: w.mon.rect.height() as u32,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        let Ok(rt) = factory.CreateHwndRenderTarget(&props, &hp) else {
            return;
        };
        let bp = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        w.bmp = rt
            .CreateBitmap(
                D2D_SIZE_U {
                    width: w.frame.width,
                    height: w.frame.height,
                },
                Some(w.frame.bgra.as_ptr() as _),
                w.frame.stride,
                &bp,
            )
            .ok();
        w.rt = Some(rt);
    }
}

fn color(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 0xFF) as f32 / 255.0,
        g: ((c >> 8) & 0xFF) as f32 / 255.0,
        b: (c & 0xFF) as f32 / 255.0,
        a,
    }
}

fn toolbar_win(st: &State) -> usize {
    st.wins.iter().position(|w| w.mon.primary).unwrap_or(0)
}

/// Window whose monitor holds `p`, or the nearest one.
fn win_at(st: &State, p: Point) -> usize {
    if let Some(i) = st.wins.iter().position(|w| w.mon.rect.contains(p)) {
        return i;
    }
    let d = |r: &Rect| {
        let dx = (r.left - p.x).max(p.x - r.right).max(0) as i64;
        let dy = (r.top - p.y).max(p.y - r.bottom).max(0) as i64;
        dx * dx + dy * dy
    };
    (0..st.wins.len())
        .min_by_key(|&i| d(&st.wins[i].mon.rect))
        .unwrap_or(0)
}

/// Width of the colour format dropdown, DIP: padding, text, chevron.
fn format_w(st: &State) -> f64 {
    let t = st
        .fonts
        .measure(draw::Face::Text, 14.0, st.prefs.color_format.name())
        .0 as f64;
    (12.0 + t + 8.0 + 28.0).ceil()
}

fn copy_label(st: &State) -> &'static str {
    if st.words.sel.is_some() {
        tr(S::OvCopySelectedText)
    } else {
        tr(S::OvCopyAllText)
    }
}

/// Width of the "Copy all text" button, DIP: icon, gap, text, padding.
fn copy_w(st: &State) -> f64 {
    let t = st.fonts.measure(draw::Face::Text, 14.0, copy_label(st)).0 as f64;
    (12.0 + 16.0 + 8.0 + t + 12.0).ceil()
}

/// Bars on screen right now: the capture bar, and in quick markup the
/// floating bar under the selection.
fn bars(st: &State) -> Vec<Bar> {
    let mut v = Vec::new();
    if st.wins.is_empty() {
        return v;
    }
    let tb = toolbar_win(st);
    let w = &st.wins[tb];
    let (style, items) = match st.aux {
        Aux::None if record_ready(st) => {
            let start = st
                .fonts
                .measure(draw::Face::Text, 14.0, tr(S::OvRecStart))
                .0 as f64;
            let timer = st.fonts.measure(draw::Face::Text, 14.0, timer_label()).0 as f64;
            (
                layout::RECORD_BAR,
                layout::record_bar(
                    (11.0 + 16.0 + 8.0 + start + 11.0).ceil(),
                    timer.ceil(),
                    multi_mic(st),
                ),
            )
        }
        Aux::None => (
            layout::CAPTURE_BAR,
            layout::main_bar(layout::MainBar {
                kind_switch: st.req.allow_kind_switch,
                snip: st.kind == Kind::Snip,
                aux: st.kind == Kind::Snip && st.phase == Phase::Select,
            }),
        ),
        Aux::ColorPicker => (layout::PICKER_BAR, layout::picker_bar(format_w(st))),
        Aux::TextExtractor => (layout::TEXT_BAR, layout::text_bar(copy_w(st))),
    };
    let l = layout::lay_out(&style, &items, w.mon.dpi);
    let (x, y) = layout::main_bar_origin(w.mon.rect.width(), l.w, w.mon.dpi);
    v.push(Bar {
        win: tb,
        rect: Rect::xywh(x, y, l.w, l.h),
        radius: style.radius,
        acrylic: true,
        items: l.offset(x, y),
    });
    if st.phase == Phase::Markup {
        if let Some(sel) = st.sel {
            let wi = win_at(
                st,
                Point::new((sel.left + sel.right) / 2, (sel.top + sel.bottom) / 2),
            );
            let w = &st.wins[wi];
            let items = layout::markup_bar(st.capture_w);
            let l = layout::lay_out(&layout::MARKUP_BAR, &items, w.mon.dpi);
            let s = sel.intersect(&w.mon.rect);
            let (x, y) = layout::floating_origin(&s, &w.mon.rect, l.w, l.h, w.mon.dpi);
            let (x, y) = (x - w.mon.rect.left, y - w.mon.rect.top);
            v.push(Bar {
                win: wi,
                rect: Rect::xywh(x, y, l.w, l.h),
                radius: layout::MARKUP_BAR.radius,
                acrylic: false,
                items: l.offset(x, y),
            });
            if st.tool == InkTool::Text {
                // Text edit bar: 8 DIP under the markup bar, centred on it;
                // above it when there is no room below.
                let mb = Rect::xywh(x, y, l.w, l.h);
                let t =
                    layout::lay_out(&layout::TEXT_EDIT_BAR, &layout::text_edit_bar(), w.mon.dpi);
                let gap = geometry::to_px(8.0, w.mon.dpi);
                let (mw, mh) = (w.mon.rect.width(), w.mon.rect.height());
                let tx = (mb.left + mb.width() / 2 - t.w / 2).clamp(0, (mw - t.w).max(0));
                let mut ty = mb.bottom + gap;
                if ty + t.h > mh {
                    ty = mb.top - gap - t.h;
                }
                v.push(Bar {
                    win: wi,
                    rect: Rect::xywh(tx, ty, t.w, t.h),
                    radius: layout::TEXT_EDIT_BAR.radius,
                    acrylic: false,
                    items: t.offset(tx, ty),
                });
            }
        }
    }
    v
}

fn client(st: &State, win: usize, p: Point) -> Point {
    let r = st.wins[win].mon.rect;
    Point::new(p.x - r.left, p.y - r.top)
}

/// What reacts under `p` (virtual pixels): open flyout, menu, then bars.
/// The quick markup teaching tip under its button, if it is up.
fn tip(st: &State) -> Option<(usize, draw::TipLayout)> {
    // Hidden while a menu is open: the mode menu drops into the same place.
    if !st.tip
        || st.menu.is_some()
        || st.aux != Aux::None
        || st.kind != Kind::Snip
        || st.phase != Phase::Select
    {
        return None;
    }
    let (win, target) = bars(st).iter().find_map(|b| {
        b.items
            .iter()
            .find(|x| x.0 == Id::QuickMarkup)
            .map(|x| (b.win, x.1))
    })?;
    let w = &st.wins[win];
    let full = Rect::xywh(0, 0, w.mon.rect.width(), w.mon.rect.height());
    Some((
        win,
        draw::tip_layout(
            &st.fonts,
            w.mon.dpi,
            &target,
            &full,
            tr(S::OvTipTitle),
            tr(S::OvTipSubtitle),
        ),
    ))
}

fn hot_at(st: &State, p: Point) -> Option<Hot> {
    if let Some((win, t)) = tip(st) {
        let c = client(st, win, p);
        if t.button.contains(c) {
            return Some(Hot::TipClose);
        }
    }
    if let Some(f) = &st.flyout {
        let c = client(st, f.win, p);
        if let Some((i, _)) = f.swatches.iter().find(|(_, r)| r.contains(c)) {
            return Some(Hot::Swatch(*i));
        }
        let pad = geometry::to_px(8.0, st.wins[f.win].mon.dpi);
        let sr = Rect::new(
            f.slider.left - pad,
            f.slider.top - pad,
            f.slider.right + pad,
            f.slider.bottom + pad,
        );
        if f.kind.has_slider() && sr.contains(c) {
            return Some(Hot::Slider);
        }
    }
    if let Some(m) = &st.menu {
        let c = client(st, m.win, p);
        if let Some(i) = m
            .items
            .iter()
            .position(|it| it.rect.contains(c) && it.enabled)
        {
            return Some(Hot::Menu(i));
        }
    }
    for b in bars(st) {
        let c = client(st, b.win, p);
        if b.rect.contains(c) {
            return layout::hit(&b.items, c.x, c.y).map(Hot::Bar);
        }
    }
    None
}

/// True if `p` is on any chrome (bar, menu, flyout), even between buttons.
fn on_chrome(st: &State, p: Point) -> bool {
    if tip(st).is_some_and(|(win, t)| t.rect.contains(client(st, win, p))) {
        return true;
    }
    if st
        .flyout
        .as_ref()
        .is_some_and(|f| f.rect.contains(client(st, f.win, p)))
    {
        return true;
    }
    if st
        .menu
        .as_ref()
        .is_some_and(|m| m.rect.contains(client(st, m.win, p)))
    {
        return true;
    }
    bars(st)
        .iter()
        .any(|b| b.rect.contains(client(st, b.win, p)))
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
        let f = |q: &Point| {
            windows_numerics::Vector2::new((q.x - origin.x) as f32, (q.y - origin.y) as f32)
        };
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
unsafe fn dim_around(
    rt: &ID2D1RenderTarget,
    full: &Rect,
    hole: &Rect,
    brush: &ID2D1SolidColorBrush,
) {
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

/// Strokes to draw: the committed ink plus the one being drawn, without a
/// text box that is being edited (drawn by `draw_ink_clipped`).
fn strokes(st: &State) -> Vec<&Stroke> {
    let hidden = st.edit.as_ref().and_then(|e| e.index);
    st.ink
        .strokes
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != hidden)
        .map(|(_, s)| s)
        .chain(st.live.as_ref())
        .collect()
}

unsafe fn draw_ink_clipped(st: &State, cx: &Ctx, sel: &Rect, origin: Point) {
    if st.ink.is_empty() && st.live.is_none() && st.edit.is_none() {
        return;
    }
    let rt = cx.rt;
    let o = (origin.x as f32, origin.y as f32);
    let clip = sel.offset(-origin.x, -origin.y);
    rt.PushAxisAlignedClip(&rf(&clip), D2D1_ANTIALIAS_MODE_ALIASED);
    draw::ink(rt, &st.fonts.dw, &strokes(st), o);
    if let Some(e) = &st.edit {
        let s = edit_stroke(st, e);
        if !e.text.is_empty() {
            draw::ink(rt, &st.fonts.dw, &[&s], o);
        }
        if let Stroke::Text { at, style, ext, .. } = &s {
            let caret = e.text[..e.caret].encode_utf16().count() as u32;
            draw::text_edit(
                cx,
                windows_numerics::Vector2::new(at.0 - o.0, at.1 - o.1),
                *ext,
                &e.text,
                style,
                caret,
                tr(S::OvTextPlaceholder),
                true,
            );
        }
    }
    rt.PopAxisAlignedClip();
}

/// Draws one monitor window. `t_ms` pins the animation clock (frame dumps);
/// otherwise the animation runs on wall time.
fn render(
    st: &State,
    idx: usize,
    rt: &ID2D1RenderTarget,
    bmp: Option<&ID2D1Bitmap>,
    t_ms: Option<f64>,
) {
    let all_bars = bars(st);
    let w = &st.wins[idx];
    let origin = Point::new(w.mon.rect.left, w.mon.rect.top);
    let to_client = |r: &Rect| r.offset(-origin.x, -origin.y);
    let full = Rect::xywh(0, 0, w.mon.rect.width(), w.mon.rect.height());
    let dpi = w.mon.dpi;
    let cx = Ctx {
        rt,
        fonts: &st.fonts,
        pal: &st.pal,
        dpi,
    };
    let frame = st.anim.as_ref().map(|a| {
        let t = t_ms.unwrap_or_else(|| a.start.elapsed().as_secs_f64() * 1000.0);
        (a, anim::at(a.kind, t))
    });
    unsafe {
        rt.BeginDraw();
        rt.SetTransform(&windows_numerics::Matrix3x2::identity());
        if let Some(b) = bmp {
            rt.DrawBitmap(
                b,
                Some(&rf(&full)),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                None,
            );
        }
        if let Some((a, f)) = &frame {
            if t_ms.is_none() && !a.first_frame.replace(true) {
                crate::metrics::event(
                    "anim_first_frame",
                    &[("since_release_ms", a.start.elapsed().as_secs_f64() * 1000.0)],
                );
            }
            if let Area::Rect(r) = &a.area {
                draw_ink_clipped(st, &cx, r, origin);
            }
            draw_capture_anim(st, rt, bmp, a, f, &full, origin, dpi);
            // The capture bar slides up and fades; the markup bar goes at once.
            if let Some(bar) = all_bars.iter().find(|b| b.win == idx && b.acrylic) {
                if f.toolbar_opacity > 0.0 {
                    let dy = geometry::to_px(f.toolbar_dy, dpi) as f32;
                    if let Ok(layer) = rt.CreateLayer(None) {
                        let params = D2D1_LAYER_PARAMETERS {
                            contentBounds: D2D_RECT_F {
                                left: f32::MIN,
                                top: f32::MIN,
                                right: f32::MAX,
                                bottom: f32::MAX,
                            },
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: windows_numerics::Matrix3x2::identity(),
                            opacity: f.toolbar_opacity as f32,
                            ..Default::default()
                        };
                        rt.SetTransform(&windows_numerics::Matrix3x2::translation(0.0, dy));
                        rt.PushLayer(&params, &layer);
                        draw_bar(st, &cx, bar);
                        rt.PopLayer();
                        rt.SetTransform(&windows_numerics::Matrix3x2::identity());
                    }
                }
            }
            let _ = rt.EndDraw(None, None);
            return;
        }
        let picker = st.aux == Aux::ColorPicker;
        let dim = rt
            .CreateSolidColorBrush(&color(0x000000, D::DIM_ALPHA), None)
            .unwrap();
        let sel_now = if picker { None } else { current_selection(st) };
        match &sel_now {
            Some(Sel::Rect(r)) => {
                let rc = to_client(r).intersect(&full);
                dim_around(rt, &full, &rc, &dim);
                if st.aux == Aux::TextExtractor && st.drag != Drag::New {
                    draw_words(st, &cx, bmp, r, origin);
                }
                if !rc.is_empty() {
                    if st.phase == Phase::Markup {
                        draw_ink_clipped(st, &cx, r, origin);
                    }
                    if st.mode == Mode::Window && st.drag == Drag::None && st.phase == Phase::Select
                    {
                        // Window placeholder: 1 px border just outside.
                        let o = Rect::new(rc.left - 1, rc.top - 1, rc.right + 1, rc.bottom + 1);
                        draw::stroke(rt, rf(&o), 0.0, 0xFFFF_FFFF, 1.0);
                    } else {
                        draw::selection_border(
                            &cx,
                            &to_client(r),
                            st.phase == Phase::Select || st.drag == Drag::New,
                        );
                    }
                    let editable = (st.phase == Phase::Markup
                        && !matches!(st.drag, Drag::New | Drag::Ink))
                        || (st.kind == Kind::Record && st.drag == Drag::None && st.sel.is_some());
                    if editable {
                        draw::handles(&cx, &to_client(r));
                    }
                }
            }
            Some(Sel::Path(p)) => {
                rt.FillRectangle(&rf(&full), &dim);
                if let (Some(geo), Some(b)) = (path_geometry(st, p, origin), bmp) {
                    if let Ok(bb) = rt.CreateBitmapBrush(b, None, None) {
                        rt.FillGeometry(&geo, &bb, None);
                    }
                    let br = rt
                        .CreateSolidColorBrush(&color(D::SELECTION_BORDER, 1.0), None)
                        .unwrap();
                    rt.DrawGeometry(&geo, &br, geometry::to_px(2.0, dpi) as f32, None);
                }
            }
            None if picker => {}
            None => {
                rt.FillRectangle(&rf(&full), &dim);
            }
        }
        // Size readout next to the cursor while drawing or resizing.
        if let Some(Sel::Rect(r)) = &sel_now {
            let c = Point::new(st.cur.x - origin.x, st.cur.y - origin.y);
            if matches!(st.drag, Drag::New | Drag::Grip(_)) && full.contains(c) {
                let off = cx.pxf(16.0);
                draw::tooltip(
                    &cx,
                    (c.x as f32 + off, c.y as f32 + off),
                    &geometry::size_readout(r),
                    &rf(&full),
                );
            }
        }
        if st.kbd
            && st.phase == Phase::Select
            && st.aux != Aux::ColorPicker
            && sel_mode(st) != Mode::Window
        {
            let c = Point::new(st.cur.x - origin.x, st.cur.y - origin.y);
            if full.contains(c) {
                draw::crosshair(&cx, (c.x as f32, c.y as f32));
            }
        }
        for bar in all_bars.iter().filter(|b| b.win == idx) {
            draw_bar(st, &cx, bar);
        }
        if let Some(m) = st.menu.as_ref().filter(|m| m.win == idx) {
            draw_menu(st, &cx, m);
        }
        if let Some(f) = st.flyout.as_ref().filter(|f| f.win == idx) {
            draw_flyout(st, &cx, f);
        }
        if let (Some(t), Some(bar)) = (
            &st.toast,
            all_bars.iter().find(|b| b.win == idx && b.acrylic),
        ) {
            let (g, c) = match t.kind {
                ToastKind::Success => (glyphs::CHECK, 0xFF00_0000 | 0x6CCB5F),
                ToastKind::Info => (glyphs::INFO, st.pal.accent_fill()),
                ToastKind::Error => (glyphs::ERROR, 0xFF00_0000 | 0xFF99A4),
            };
            let c = if !st.pal.dark && t.kind == ToastKind::Success {
                0xFF0F_7B0F
            } else if !st.pal.dark && t.kind == ToastKind::Error {
                0xFFC4_2B1C
            } else {
                c
            };
            draw::toast(&cx, &bar.rect, g, c, t.text);
        }
        if let Some(id) = st.hint {
            if let Some((_, r)) = all_bars
                .iter()
                .filter(|b| b.win == idx)
                .find_map(|b| b.items.iter().find(|x| x.0 == id))
            {
                if let Some(text) = hint_text(st, id) {
                    draw::tooltip_below(&cx, r, text, &rf(&full));
                }
            }
        }
        if let Some((_, t)) = tip(st).filter(|(win, _)| *win == idx) {
            let l = Look {
                hover: st.hover == Some(Hot::TipClose),
                pressed: st.pressed == Some(Hot::TipClose) && st.hover == Some(Hot::TipClose),
                ..Default::default()
            };
            draw::teaching_tip(
                &cx,
                &t,
                tr(S::OvTipTitle),
                tr(S::OvTipSubtitle),
                tr(S::OvGotIt),
                l,
            );
        }
        if picker && st.menu.is_none() && w.mon.rect.contains(st.cur) && !on_chrome(st, st.cur) {
            if let Some(b) = bmp {
                let c = Point::new(st.cur.x - origin.x, st.cur.y - origin.y);
                let rgb = pixel_at(st, st.cur).unwrap_or(0);
                let text =
                    st.prefs
                        .color_format
                        .format((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
                draw::magnifier(&cx, b, (c.x, c.y), &full, rgb, &text);
            }
        }
        let _ = rt.EndDraw(None, None);
    }
}

/// Colour of the frozen frame at `p` (virtual px), 0xRRGGBB.
fn pixel_at(st: &State, p: Point) -> Option<u32> {
    let w = st.wins.iter().find(|w| w.mon.rect.contains(p))?;
    let (x, y) = (
        (p.x - w.mon.rect.left) as u32,
        (p.y - w.mon.rect.top) as u32,
    );
    if x >= w.frame.width || y >= w.frame.height {
        return None;
    }
    let o = (y * w.frame.stride + x * 4) as usize;
    let px = &w.frame.bgra[o..o + 3];
    Some((px[2] as u32) << 16 | (px[1] as u32) << 8 | px[0] as u32)
}

/// Text extractor result: everything in the scanned area but the words is
/// masked; selected words get an accent highlight.
unsafe fn draw_words(st: &State, cx: &Ctx, bmp: Option<&ID2D1Bitmap>, area: &Rect, origin: Point) {
    if st.words.is_empty() {
        return;
    }
    let rt = cx.rt;
    let a = area.offset(-origin.x, -origin.y);
    draw::fill(rt, rf(&a), 0.0, st.pal.text_mask());
    let accent = style::argb(0.4, st.pal.accent_fill());
    for (i, w) in st.words.words.iter().enumerate() {
        let r = w.rect.offset(-origin.x, -origin.y);
        if let Some(b) = bmp {
            rt.DrawBitmap(
                b,
                Some(&rf(&r)),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                Some(&rf(&r)),
            );
        }
        if st.words.is_selected(i) {
            draw::fill(rt, rf(&r), cx.pxf(2.0), accent);
        }
    }
}

fn blurred<'a>(st: &'a State, win: usize, r: &Rect) -> Option<std::cell::Ref<'a, Frame>> {
    let pos = st
        .blur
        .borrow()
        .iter()
        .position(|(w, rr, _)| *w == win && rr == r);
    let pos = match pos {
        Some(p) => p,
        None => {
            let f = acrylic::blurred_strip(&st.wins[win].frame, r);
            let mut b = st.blur.borrow_mut();
            b.push((win, *r, f));
            b.len() - 1
        }
    };
    Some(std::cell::Ref::map(st.blur.borrow(), |v| &v[pos].2))
}

fn look(st: &State, id: Id) -> Look {
    let hover = match st.hover {
        Some(Hot::Bar(h)) => Some(h),
        _ => None,
    };
    let pressed = match st.pressed {
        Some(Hot::Bar(h)) => Some(h),
        _ => None,
    };
    let mut l = draw::look(id, hover, pressed, st.focus);
    // A button whose menu or flyout is open looks pressed.
    let open = match st.menu.as_ref().map(|m| m.kind) {
        Some(MenuKind::Modes) => id == Id::ModeDrop,
        Some(MenuKind::Shapes) => id == Id::Shapes,
        Some(MenuKind::CaptureActions) => id == Id::CaptureMenu,
        Some(MenuKind::Formats) => id == Id::Format,
        Some(MenuKind::TextOptions) => id == Id::Options,
        Some(MenuKind::Families) => id == Id::FontFamily,
        Some(MenuKind::Sizes) => id == Id::FontSize,
        Some(MenuKind::Aligns) => id == Id::Align,
        Some(MenuKind::Mics) => id == Id::RecMic,
        None => st.flyout.as_ref().is_some_and(|f| {
            matches!(f.kind, FlyoutKind::TextColor | FlyoutKind::TextBg) && f.kind.anchor() == id
        }),
    };
    if open {
        l.pressed = true;
    }
    l
}

unsafe fn draw_bar(st: &State, cx: &Ctx, bar: &Bar) {
    if bar.acrylic {
        let b = blurred(st, bar.win, &bar.rect);
        draw::bar_background(cx, &bar.rect, bar.radius, b.as_deref(), Some(&st.noise));
    } else {
        draw::flyout(cx, &bar.rect);
    }
    let capture = bar.items.iter().find(|x| x.0 == Id::Capture).map(|x| x.1);
    for (id, r) in &bar.items {
        let l = look(st, *id);
        match id {
            Id::Separator => draw::separator(cx, r),
            Id::KindSwitch => draw::kind_switch(cx, r, st.kind == Kind::Record, l),
            Id::ModeDrop => draw::dropdown(cx, r, glyphs::for_mode(st.mode), "", l),
            Id::Format => draw::dropdown(cx, r, "", st.prefs.color_format.name(), l),
            Id::CopyAll => draw::icon_text_button(
                cx,
                r,
                glyphs::COPY,
                copy_label(st),
                Look {
                    disabled: st.words.is_empty(),
                    ..l
                },
            ),
            Id::QuickMarkup => draw::toggle_button(
                cx,
                r,
                glyphs::QUICK_MARKUP,
                Look {
                    checked: st.prefs.quick_markup,
                    ..l
                },
            ),
            Id::RecStart => draw::accent_button(cx, r, glyphs::RECORD, tr(S::OvRecStart), l),
            Id::RecTimer => {
                // DurationTimerControlForegroundBrush_Inactive:
                // SystemBaseMediumColor (60 % of the text colour).
                let c = if cx.pal.dark {
                    0x99FF_FFFF
                } else {
                    0x9900_0000
                };
                draw::centered_text(cx, r, timer_label(), c)
            }
            Id::RecMic if multi_mic(st) => draw::mic_dropdown(
                cx,
                r,
                if st.rec_mic {
                    glyphs::MIC_ON
                } else {
                    glyphs::MIC_OFF
                },
                l,
            ),
            Id::RecMic => draw::subtle_button(
                cx,
                r,
                if st.rec_mic && st.mic_ok == Some(true) {
                    glyphs::MIC_ON
                } else {
                    glyphs::MIC_OFF
                },
                Look {
                    disabled: st.mic_ok != Some(true),
                    ..l
                },
            ),
            Id::RecSystem => draw::subtle_button(
                cx,
                r,
                if st.rec_sys {
                    glyphs::SYSTEM_AUDIO_ON
                } else {
                    glyphs::SYSTEM_AUDIO_OFF
                },
                l,
            ),
            Id::RecCancel => draw::subtle_button(cx, r, glyphs::CLOSE, l),
            Id::Capture => {}
            Id::CaptureMenu => {
                if let Some(m) = capture {
                    draw::split_button(cx, &m, r, tr(S::OvCapture), look(st, Id::Capture), l);
                }
            }
            Id::Pen => draw::ink_button(
                cx,
                r,
                glyphs::PEN,
                Look {
                    checked: st.tool == InkTool::Pen,
                    ..l
                },
                Some(st.prefs.pen_rgb()),
            ),
            Id::Highlighter => draw::ink_button(
                cx,
                r,
                glyphs::HIGHLIGHTER,
                Look {
                    checked: st.tool == InkTool::Highlighter,
                    ..l
                },
                Some(st.prefs.highlighter_rgb()),
            ),
            Id::Eraser => draw::ink_button(
                cx,
                r,
                glyphs::STROKE_ERASER,
                Look {
                    checked: st.tool == InkTool::Eraser,
                    ..l
                },
                None,
            ),
            Id::Shapes => {
                let g = match st.tool {
                    InkTool::Shape(k) => shape_glyph(k),
                    _ => glyphs::SHAPES,
                };
                draw::ink_button(
                    cx,
                    r,
                    g,
                    Look {
                        checked: matches!(st.tool, InkTool::Shape(_)),
                        ..l
                    },
                    None,
                )
            }
            Id::Text => draw::ink_button(
                cx,
                r,
                glyphs::TEXT,
                Look {
                    checked: st.tool == InkTool::Text,
                    ..l
                },
                None,
            ),
            Id::FontFamily => draw::dropdown(cx, r, "", st.prefs.text_family(), l),
            Id::FontSize => draw::dropdown(cx, r, "", &size_label(st.prefs.text_size), l),
            Id::Bold | Id::Italic | Id::Underline => {
                let on = match id {
                    Id::Bold => st.prefs.text_bold,
                    Id::Italic => st.prefs.text_italic,
                    _ => st.prefs.text_underline,
                };
                draw::toggle_button(cx, r, glyphs::for_id(*id), Look { checked: on, ..l })
            }
            Id::Align => draw::dropdown(cx, r, align_glyph(text_align(&st.prefs)), "", l),
            Id::TextColor => {
                draw::color_dropdown(cx, r, glyphs::FONT_COLOR, Some(st.prefs.text_rgb()), l)
            }
            Id::TextBg => {
                draw::color_dropdown(cx, r, glyphs::TEXT_HIGHLIGHT, st.prefs.text_bg_rgb(), l)
            }
            Id::Undo => draw::subtle_button(
                cx,
                r,
                glyphs::UNDO,
                Look {
                    disabled: !st.ink.can_undo(),
                    ..l
                },
            ),
            Id::Redo => draw::subtle_button(
                cx,
                r,
                glyphs::REDO,
                Look {
                    disabled: !st.ink.can_redo(),
                    ..l
                },
            ),
            _ => draw::subtle_button(cx, r, glyphs::for_id(*id), l),
        }
    }
}

/// Tooltip of a bar button, in the original's wording.
fn hint_text(st: &State, id: Id) -> Option<&'static str> {
    Some(tr(match id {
        Id::ModeDrop if st.kind == Kind::Record => S::OvRecordArea,
        Id::ModeDrop => S::OvSnipArea,
        Id::QuickMarkup => S::OvQuickMarkupTip,
        Id::ColorPicker => S::OvColorPicker,
        Id::TextExtractor => S::OvTextExtractor,
        Id::Close => S::OvCloseTip,
        Id::Back => S::OvBackTip,
        Id::Format => S::OvFormatTip,
        Id::CopyAll => S::OvCopyAllTextTip,
        Id::Options => S::OvMoreOptions,
        Id::Cancel => S::OvCancelTip,
        Id::Capture => S::OvCapture,
        Id::Share => S::OvShare,
        Id::Pen => S::OvPen,
        Id::Highlighter => S::OvHighlighter,
        Id::Eraser => S::OvEraser,
        Id::Shapes => S::OvShapes,
        Id::Text => S::OvText,
        Id::Undo => S::OvUndoTip,
        Id::Redo => S::OvRedoTip,
        Id::Delete => S::OvDiscardTip,
        Id::FontFamily => S::OvFont,
        Id::FontSize => S::OvFontSize,
        Id::Bold => S::OvBold,
        Id::Italic => S::OvItalic,
        Id::Underline => S::OvUnderline,
        Id::Align => S::OvAlign,
        Id::TextColor => S::OvTextColor,
        Id::TextBg => S::OvTextHighlight,
        Id::RecStart => S::OvRecStartTip,
        Id::RecMic if st.mic_ok != Some(true) => return None,
        // The original sets no tooltip on MultiMicrophoneToggleButton.
        Id::RecMic if multi_mic(st) => return None,
        Id::RecMic if st.rec_mic => S::OvMicMute,
        Id::RecMic => S::OvMicUnmute,
        Id::RecSystem if st.rec_sys => S::OvSysMute,
        Id::RecSystem => S::OvSysUnmute,
        Id::RecCancel => S::OvRecCancelTip,
        Id::KindSwitch | Id::CaptureMenu | Id::Separator | Id::RecTimer => return None,
    }))
}

/// The pointer moved onto something else: hide the tooltip and, over a
/// button that has one, show it after the system hover time.
fn hint_hover(st: &mut State) {
    let Some(w) = st.wins.first() else { return };
    let hwnd = w.hwnd;
    st.hint = None;
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_HINT);
    }
    if let Some(Hot::Bar(id)) = st.hover {
        if hint_text(st, id).is_some() && st.pressed.is_none() {
            let mut ms = 0u32;
            unsafe {
                let _ = SystemParametersInfoW(
                    SPI_GETMOUSEHOVERTIME,
                    0,
                    Some(&mut ms as *mut u32 as *mut _),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
                SetTimer(Some(hwnd), TIMER_HINT, if ms == 0 { 400 } else { ms }, None);
            }
        }
    }
}

fn size_label(v: f32) -> String {
    format!("{}", v.round() as i32)
}

const SIZE_LABELS: [&str; 15] = [
    "8", "9", "10", "11", "12", "14", "16", "18", "20", "24", "28", "36", "48", "60", "72",
];

fn text_align(p: &prefs::Prefs) -> Align {
    match p.text_align {
        1 => Align::Center,
        2 => Align::Right,
        _ => Align::Left,
    }
}

fn align_glyph(a: Align) -> &'static str {
    match a {
        Align::Left => glyphs::ALIGN_LEFT,
        Align::Center => glyphs::ALIGN_CENTER,
        Align::Right => glyphs::ALIGN_RIGHT,
    }
}

/// Text style from the text tool's settings, for a monitor at `dpi`.
fn text_style(p: &prefs::Prefs, dpi: u32) -> TextStyle {
    TextStyle {
        family: p.text_family(),
        size: p.text_size * dpi as f32 / 96.0,
        color: 0xFF00_0000 | p.text_rgb(),
        bg: p.text_bg_rgb().map(|c| 0xFF00_0000 | c).unwrap_or(0),
        bold: p.text_bold,
        italic: p.text_italic,
        underline: p.text_underline,
        align: text_align(p),
    }
}

/// The text tool's settings from an existing box (to edit it again).
fn load_text_style(p: &mut prefs::Prefs, s: &TextStyle, dpi: u32) {
    p.text_family = s.family.into();
    p.text_size = (s.size * 96.0 / dpi as f32).round();
    let rgb = s.color & 0xFF_FFFF;
    if let Some(i) = prefs::PEN_COLORS.iter().position(|c| *c == rgb) {
        p.text_color = i;
    }
    p.text_bg = if s.bg == 0 {
        None
    } else {
        prefs::HIGHLIGHTER_COLORS
            .iter()
            .position(|c| *c == s.bg & 0xFF_FFFF)
    };
    p.text_bold = s.bold;
    p.text_italic = s.italic;
    p.text_underline = s.underline;
    p.text_align = match s.align {
        Align::Left => 0,
        Align::Center => 1,
        Align::Right => 2,
    };
}

/// The edited box as a stroke; an empty box is sized for its placeholder.
fn edit_stroke(st: &State, e: &TextEdit) -> Stroke {
    let style = text_style(&st.prefs, e.dpi);
    let shown = if e.text.is_empty() {
        tr(S::OvTextPlaceholder)
    } else {
        e.text.as_str()
    };
    let ext = draw::text_extent(&st.fonts.dw, shown, &style);
    Stroke::Text {
        at: e.at,
        text: e.text.clone(),
        style,
        ext,
    }
}

/// Ends typing: the box goes into the ink (or out of it, if emptied).
fn finish_edit(st: &mut State) {
    let Some(e) = st.edit.take() else { return };
    let s = edit_stroke(st, &e);
    let empty = e.text.trim().is_empty();
    match (e.index, empty) {
        (Some(i), true) => st.ink.remove(i),
        (Some(i), false) => st.ink.replace(i, s),
        (None, false) => st.ink.add(s),
        (None, true) => {}
    }
}

/// Text tool click at `p` inside the selection: move the caret in the box
/// being edited, edit an existing box again, or start a new one.
fn text_click(st: &mut State, p: Point) {
    let q = (p.x as f32, p.y as f32);
    if let Some(e) = &st.edit {
        if let Stroke::Text { at, style, ext, .. } = edit_stroke(st, e) {
            if q.0 >= at.0 && q.0 <= at.0 + ext.0 && q.1 >= at.1 && q.1 <= at.1 + ext.1 {
                let u = draw::text_hit(&st.fonts.dw, &e.text, &style, (q.0 - at.0, q.1 - at.1));
                let caret = byte_at_utf16(&e.text, u);
                if let Some(e) = st.edit.as_mut() {
                    e.caret = caret;
                }
                return;
            }
        }
    }
    finish_edit(st);
    let dpi = st.wins[win_at(st, p)].mon.dpi;
    let tol = geometry::to_px(4.0, dpi) as f32;
    if let Some(i) = st.ink.text_at(q, tol) {
        if let Stroke::Text {
            at, text, style, ..
        } = st.ink.strokes[i].clone()
        {
            let d = st.wins[win_at(st, Point::new(at.0 as i32, at.1 as i32))]
                .mon
                .dpi;
            load_text_style(&mut st.prefs, &style, d);
            prefs::save(&st.prefs);
            let u = draw::text_hit(&st.fonts.dw, &text, &style, (q.0 - at.0, q.1 - at.1));
            let caret = byte_at_utf16(&text, u);
            st.edit = Some(TextEdit {
                index: Some(i),
                at,
                text,
                caret,
                dpi: d,
            });
            return;
        }
    }
    // A new box, with the caret's line centred on the click.
    let style = text_style(&st.prefs, dpi);
    let pad = draw::text_pad(&style);
    let (_, h) = draw::text_extent(&st.fonts.dw, tr(S::OvTextPlaceholder), &style);
    st.edit = Some(TextEdit {
        index: None,
        at: (q.0 - pad, q.1 - h / 2.0),
        text: String::new(),
        caret: 0,
        dpi,
    });
}

fn byte_at_utf16(s: &str, u: u32) -> usize {
    let mut n = 0u32;
    for (i, c) in s.char_indices() {
        if n >= u {
            return i;
        }
        n += c.len_utf16() as u32;
    }
    s.len()
}

/// Typing into the edited box (WM_CHAR).
fn on_char(c: u32) {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else { return };
        // Ctrl shortcuts arrive as control characters (or, posted, as
        // letters): never text.
        if st.ctrl {
            return;
        }
        let Some(e) = st.edit.as_mut() else { return };
        match c {
            0x08 => {
                if let Some((i, _)) = e.text[..e.caret].char_indices().last() {
                    e.text.replace_range(i..e.caret, "");
                    e.caret = i;
                }
            }
            0x0D => {
                e.text.insert(e.caret, '\n');
                e.caret += 1;
            }
            c if c < 0x20 || c == 0x7F => {}
            c => {
                if let Some(ch) = char::from_u32(c) {
                    e.text.insert(e.caret, ch);
                    e.caret += ch.len_utf8();
                }
            }
        }
        invalidate_all(st);
    });
}

/// Keys while typing into a box. Returns true if the key was used.
fn edit_key(st: &mut State, vk: u16, ctrl: bool) -> bool {
    if ctrl {
        let flag = match vk {
            0x42 => &mut st.prefs.text_bold,
            0x49 => &mut st.prefs.text_italic,
            0x55 => &mut st.prefs.text_underline,
            _ => return false,
        };
        *flag = !*flag;
        prefs::save(&st.prefs);
        return true;
    }
    if vk == 0x1B {
        finish_edit(st);
        return true;
    }
    let Some(e) = st.edit.as_mut() else {
        return false;
    };
    let prev = e.text[..e.caret].char_indices().last().map(|(i, _)| i);
    let next = e.text[e.caret..]
        .chars()
        .next()
        .map(|c| e.caret + c.len_utf8());
    match vk {
        0x25 => e.caret = prev.unwrap_or(0),
        0x27 => e.caret = next.unwrap_or(e.caret),
        0x24 => e.caret = e.text[..e.caret].rfind('\n').map(|i| i + 1).unwrap_or(0),
        0x23 => {
            e.caret = e.text[e.caret..]
                .find('\n')
                .map(|i| e.caret + i)
                .unwrap_or(e.text.len())
        }
        0x2E => {
            if let Some(n) = next {
                e.text.replace_range(e.caret..n, "");
            }
        }
        // Enter and Backspace come as WM_CHAR, like everything typed.
        _ => {}
    }
    true
}

fn shape_glyph(k: ShapeKind) -> &'static str {
    match k {
        ShapeKind::Square => glyphs::SQUARE,
        ShapeKind::Oval => glyphs::OVAL,
        ShapeKind::Line => glyphs::LINE,
        ShapeKind::Arrow => glyphs::ARROW,
    }
}

unsafe fn draw_menu(st: &State, cx: &Ctx, m: &Menu) {
    draw::flyout(cx, &m.rect);
    for (i, it) in m.items.iter().enumerate() {
        if it.act == Act::Separator {
            let y = (it.rect.top + it.rect.bottom) / 2;
            draw::hline(cx, m.rect.left + 1, m.rect.right - 1, y);
            continue;
        }
        let l = Look {
            hover: st.hover == Some(Hot::Menu(i)),
            pressed: st.pressed == Some(Hot::Menu(i)) && st.hover == Some(Hot::Menu(i)),
            disabled: !it.enabled,
            ..Default::default()
        };
        if m.kind == MenuKind::Mics {
            let radio = matches!(it.act, Act::Mic(_));
            draw::mic_menu_item(cx, &it.rect, radio, it.checked, &it.label, l);
        } else if it.enabled {
            draw::menu_item(cx, &it.rect, it.glyph, &it.label, it.checked, l);
        } else {
            let dim = Ctx {
                rt: cx.rt,
                fonts: cx.fonts,
                pal: cx.pal,
                dpi: cx.dpi,
            };
            cx.rt.PushLayer(
                &D2D1_LAYER_PARAMETERS {
                    contentBounds: rf(&it.rect),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: windows_numerics::Matrix3x2::identity(),
                    opacity: 0.4,
                    ..Default::default()
                },
                &cx.rt.CreateLayer(None).unwrap(),
            );
            draw::menu_item(&dim, &it.rect, it.glyph, &it.label, false, Look::default());
            cx.rt.PopLayer();
        }
    }
}

unsafe fn draw_flyout(st: &State, cx: &Ctx, f: &Flyout) {
    draw::flyout(cx, &f.rect);
    let (colors, sel): (&[u32], usize) = match f.kind {
        FlyoutKind::Pen => (&prefs::PEN_COLORS, st.prefs.pen_color),
        FlyoutKind::Highlighter => (&prefs::HIGHLIGHTER_COLORS, st.prefs.highlighter_color),
        FlyoutKind::TextColor => (&prefs::PEN_COLORS, st.prefs.text_color),
        FlyoutKind::TextBg => (
            &prefs::HIGHLIGHTER_COLORS,
            st.prefs.text_bg.unwrap_or(prefs::HIGHLIGHTER_COLORS.len()),
        ),
    };
    for (i, r) in &f.swatches {
        if st.fly_focus == Some(Hot::Swatch(*i)) {
            draw::focus_ring(cx, r, 4.0);
        }
        let hover = st.hover == Some(Hot::Swatch(*i));
        match colors.get(*i) {
            Some(c) => draw::swatch(cx, r, *c, *i == sel, hover),
            None => {
                // "No highlight": white with a red slash.
                draw::swatch(cx, r, 0xFFFFFF, *i == sel, hover);
                let k = cx.pxf(11.0);
                if let Some(b) = draw::brush(cx.rt, 0xFFE8_1224) {
                    cx.rt.DrawLine(
                        windows_numerics::Vector2::new(r.right as f32 - k, r.top as f32 + k),
                        windows_numerics::Vector2::new(r.left as f32 + k, r.bottom as f32 - k),
                        &b,
                        cx.pxf(2.0),
                        None,
                    );
                }
            }
        }
    }
    if !f.kind.has_slider() {
        return;
    }
    let highlighter = f.kind == FlyoutKind::Highlighter;
    if st.fly_focus == Some(Hot::Slider) {
        draw::focus_ring(cx, &f.slider, 4.0);
    }
    let t = slider_t(st, highlighter);
    draw::slider(
        cx,
        &f.slider,
        t,
        st.hover == Some(Hot::Slider) || st.drag == Drag::Slider,
    );
    // Size preview: a dot of the current size and colour at the right.
    let (w, rgb) = if highlighter {
        (st.prefs.highlighter_width, st.prefs.highlighter_rgb())
    } else {
        (st.prefs.pen_width, st.prefs.pen_rgb())
    };
    let d = cx.pxf(w as f64);
    let x = f.slider.right as f32 + cx.pxf(28.0);
    let y = (f.slider.top + f.slider.bottom) as f32 / 2.0;
    if let Some(b) = draw::brush(cx.rt, 0xFF00_0000 | rgb) {
        cx.rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: windows_numerics::Vector2::new(x, y),
                radiusX: d / 2.0,
                radiusY: d / 2.0,
            },
            &b,
        );
    }
}

fn slider_t(st: &State, highlighter: bool) -> f32 {
    let ((lo, hi), v) = if highlighter {
        (prefs::HIGHLIGHTER_SIZES, st.prefs.highlighter_width)
    } else {
        (prefs::PEN_SIZES, st.prefs.pen_width)
    };
    (v - lo) / (hi - lo)
}

fn set_slider(st: &mut State, p: Point) {
    let Some(f) = &st.flyout else { return };
    let c = client(st, f.win, p);
    let t = ((c.x - f.slider.left) as f32 / f.slider.width().max(1) as f32).clamp(0.0, 1.0);
    if f.kind == FlyoutKind::Highlighter {
        let (lo, hi) = prefs::HIGHLIGHTER_SIZES;
        st.prefs.highlighter_width = (lo + t * (hi - lo)).round();
    } else {
        let (lo, hi) = prefs::PEN_SIZES;
        st.prefs.pen_width = (lo + t * (hi - lo)).round();
    }
}

/// One frame of the capture feedback: the dim fading out around the
/// captured area, the accent flash and the white outline.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_capture_anim(
    st: &State,
    rt: &ID2D1RenderTarget,
    bmp: Option<&ID2D1Bitmap>,
    a: &Anim,
    f: &anim::Frame,
    full: &Rect,
    origin: Point,
    dpi: u32,
) {
    let accent = crate::theme::accent();
    let dim_a = D::DIM_ALPHA * f.smoke as f32;
    match &a.area {
        Area::Rect(r) => {
            let r = r.offset(-origin.x, -origin.y).intersect(full);
            if a.kind == anim::Kind::ScreenshotTaken && dim_a > 0.0 {
                let dim = rt
                    .CreateSolidColorBrush(&color(0x000000, dim_a), None)
                    .unwrap();
                dim_around(rt, full, &r, &dim);
            }
            if r.is_empty() {
                return;
            }
            if f.flash > 0.0 {
                let b = rt
                    .CreateSolidColorBrush(&color(accent, f.flash as f32), None)
                    .unwrap();
                rt.FillRectangle(&rf(&r), &b);
            }
            if f.outline > 0.0 {
                // XAML strokes a Rectangle inside its bounds.
                let t = geometry::to_px(D::FLASH_OUTLINE, dpi) as f32;
                let fr = rf(&r);
                let b = rt
                    .CreateSolidColorBrush(&color(0xFFFFFF, f.outline as f32), None)
                    .unwrap();
                rt.DrawRectangle(
                    &D2D_RECT_F {
                        left: fr.left + t / 2.0,
                        top: fr.top + t / 2.0,
                        right: fr.right - t / 2.0,
                        bottom: fr.bottom - t / 2.0,
                    },
                    &b,
                    t,
                    None,
                );
            }
        }
        Area::Path(p) => {
            if dim_a > 0.0 {
                let dim = rt
                    .CreateSolidColorBrush(&color(0x000000, dim_a), None)
                    .unwrap();
                rt.FillRectangle(&rf(full), &dim);
            }
            if let Some(geo) = path_geometry(st, p, origin) {
                if let Some(b) = bmp {
                    if let Ok(bb) = rt.CreateBitmapBrush(b, None, None) {
                        rt.FillGeometry(&geo, &bb, None);
                    }
                }
                if f.freeform > 0.0 {
                    let b = rt
                        .CreateSolidColorBrush(&color(accent, f.freeform as f32), None)
                        .unwrap();
                    rt.FillGeometry(&geo, &b, None);
                }
            }
        }
    }
}

enum Sel {
    Rect(Rect),
    Path(Vec<Point>),
}

/// The text extractor always selects a rectangle.
fn sel_mode(st: &State) -> Mode {
    if st.aux == Aux::TextExtractor {
        Mode::Rectangle
    } else {
        st.mode
    }
}

fn current_selection(st: &State) -> Option<Sel> {
    if st.phase == Phase::Markup {
        return match st.drag {
            Drag::New => Some(Sel::Rect(Rect::from_drag(st.start, st.cur))),
            _ => st.sel.map(Sel::Rect),
        };
    }
    match sel_mode(st) {
        Mode::Freeform => {
            if st.path.is_empty() {
                None
            } else {
                Some(Sel::Path(st.path.clone()))
            }
        }
        Mode::Window if st.drag == Drag::None => picked_window(st).map(Sel::Rect),
        Mode::Fullscreen => st
            .wins
            .iter()
            .find(|w| w.mon.rect.contains(st.cur))
            .map(|w| Sel::Rect(w.mon.rect)),
        _ => match st.drag {
            Drag::New => Some(Sel::Rect(Rect::from_drag(st.start, st.cur))),
            _ => st.sel.map(Sel::Rect),
        },
    }
}

/// Window mode target: the one the arrow keys picked, else the one under
/// the pointer.
fn picked_window(st: &State) -> Option<Rect> {
    if st.kbd {
        if let Some((_, r)) = st.win_pick.and_then(|i| st.windows.get(i)) {
            return Some(r.intersect(&st.vrect));
        }
    }
    window_at(st, st.cur)
}

/// Windows the arrow keys visit, top first: those on screen.
fn pickable_windows(st: &State) -> Vec<usize> {
    (0..st.windows.len())
        .filter(|&i| !st.windows[i].1.intersect(&st.vrect).is_empty())
        .collect()
}

/// The selected swatch of a flyout.
fn flyout_sel(st: &State, kind: FlyoutKind) -> usize {
    match kind {
        FlyoutKind::Pen => st.prefs.pen_color,
        FlyoutKind::Highlighter => st.prefs.highlighter_color,
        FlyoutKind::TextColor => st.prefs.text_color,
        FlyoutKind::TextBg => st.prefs.text_bg.unwrap_or(prefs::HIGHLIGHTER_COLORS.len()),
    }
}

/// Keys inside an open colour flyout: arrows move between swatches (five
/// to a row) or change the size on the slider, Tab switches between the
/// swatches and the slider, Enter or Space picks the swatch.
fn flyout_key(st: &mut State, vk: u16) -> Option<Option<Outcome>> {
    const TAB: u16 = 0x09;
    const ENTER: u16 = 0x0D;
    const SPACE: u16 = 0x20;
    let f = st.flyout.as_ref()?;
    let (kind, n, slider) = (f.kind, f.swatches.len(), f.kind.has_slider());
    let nav = matches!(
        vk,
        TAB | ENTER | SPACE | keys::VK_LEFT | keys::VK_RIGHT | keys::VK_UP | keys::VK_DOWN
    );
    if !nav || n == 0 {
        return None;
    }
    let cur = st
        .fly_focus
        .unwrap_or(Hot::Swatch(flyout_sel(st, kind).min(n - 1)));
    let next = match (cur, vk) {
        (Hot::Swatch(_), TAB) if slider => Hot::Slider,
        (Hot::Slider, TAB) => Hot::Swatch(flyout_sel(st, kind).min(n - 1)),
        (Hot::Swatch(i), ENTER | SPACE) => {
            let o = activate(st, Hot::Swatch(i));
            st.fly_focus = Some(Hot::Swatch(i));
            return Some(o);
        }
        (Hot::Swatch(i), keys::VK_LEFT) => Hot::Swatch((i + n - 1) % n),
        (Hot::Swatch(i), keys::VK_RIGHT) => Hot::Swatch((i + 1) % n),
        (Hot::Swatch(i), keys::VK_UP) => Hot::Swatch(if i >= 5 { i - 5 } else { i }),
        (Hot::Swatch(i), keys::VK_DOWN) => Hot::Swatch(if i + 5 < n { i + 5 } else { i }),
        (Hot::Slider, keys::VK_LEFT | keys::VK_DOWN | keys::VK_RIGHT | keys::VK_UP) => {
            let up = matches!(vk, keys::VK_RIGHT | keys::VK_UP);
            let d = if up { 1.0 } else { -1.0 };
            if kind == FlyoutKind::Highlighter {
                let (lo, hi) = prefs::HIGHLIGHTER_SIZES;
                st.prefs.highlighter_width = (st.prefs.highlighter_width + d).clamp(lo, hi);
            } else {
                let (lo, hi) = prefs::PEN_SIZES;
                st.prefs.pen_width = (st.prefs.pen_width + d).clamp(lo, hi);
            }
            prefs::save(&st.prefs);
            Hot::Slider
        }
        (c, _) => c,
    };
    st.fly_focus = Some(next);
    Some(None)
}

fn window_at(st: &State, p: Point) -> Option<Rect> {
    st.windows
        .iter()
        .find(|(_, r)| r.contains(p))
        .map(|(_, r)| r.intersect(&st.vrect))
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

/// Builds the outcome from the frozen frames. Runs on mouse up, so it is
/// on the clipboard latency path: only a crop, no encoding.
fn finish_image(st: &State, r: Rect, path: Option<&[Point]>) -> Option<Outcome> {
    let r = r.intersect(&st.vrect);
    if r.is_empty() {
        return None;
    }
    let mut out = Frame {
        width: r.width() as u32,
        height: r.height() as u32,
        stride: r.width() as u32 * 4,
        bgra: vec![255u8; (r.width() * r.height() * 4) as usize],
    };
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
    Some(Outcome::Image {
        frame: out,
        rect: r,
        mode: st.mode,
        t_release: std::time::Instant::now(),
        post: Post::Normal,
    })
}

/// Quick markup: the selection with the ink drawn in, as an image outcome.
fn commit_markup(st: &mut State, how: Post) -> Option<Outcome> {
    finish_edit(st);
    let sel = st.sel?;
    let mut o = finish_image(st, sel, None)?;
    if let Outcome::Image {
        frame, rect, post, ..
    } = &mut o
    {
        *post = how;
        if !st.ink.is_empty() {
            flatten(st, frame, Point::new(rect.left, rect.top));
        }
    }
    Some(o)
}

/// Draws the ink onto `frame` (whose top-left is `origin` in virtual
/// pixels) with a software Direct2D target, the same drawing as on screen.
fn flatten(st: &State, frame: &mut Frame, origin: Point) {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    let (w, h) = (frame.width, frame.height);
    unsafe {
        let Ok(wic) = CoCreateInstance::<_, IWICImagingFactory>(
            &CLSID_WICImagingFactory,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return;
        };
        let Ok(wb) = wic.CreateBitmapFromMemory(
            w,
            h,
            &GUID_WICPixelFormat32bppPBGRA,
            frame.stride,
            &frame.bgra,
        ) else {
            return;
        };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let Ok(rt) = st.factory.CreateWicBitmapRenderTarget(&wb, &props) else {
            return;
        };
        rt.BeginDraw();
        draw::ink(
            &rt,
            &st.fonts.dw,
            &strokes(st),
            (origin.x as f32, origin.y as f32),
        );
        if rt.EndDraw(None, None).is_err() {
            return;
        }
        let mut px = vec![0u8; (frame.stride * h) as usize];
        if wb
            .CopyPixels(std::ptr::null(), frame.stride, &mut px)
            .is_ok()
        {
            // Opaque base: premultiplied equals straight; keep alpha opaque.
            for a in px.chunks_mut(4) {
                a[3] = 255;
            }
            frame.bgra = px;
        }
    }
}

fn done(notify: HWND, o: Outcome) {
    let area = match &o {
        // The Save As dialog must not sit under a closing overlay.
        Outcome::Image {
            post: Post::SaveTo | Post::Share,
            ..
        } => None,
        Outcome::Image {
            rect,
            mode: Mode::Fullscreen,
            ..
        } => Some((anim::Kind::SnapshotTaken, Area::Rect(*rect))),
        Outcome::Image {
            mode: Mode::Freeform,
            ..
        } => {
            let p = STATE
                .with(|s| s.borrow().as_ref().map(|st| st.path.clone()))
                .unwrap_or_default();
            Some((anim::Kind::ScreenshotTaken, Area::Path(p)))
        }
        Outcome::Image { rect, .. } => Some((anim::Kind::ScreenshotTaken, Area::Rect(*rect))),
        _ => None,
    };
    // Test hook: keep the image that would go on the clipboard.
    if let (Some(dir), Outcome::Image { frame, .. }) = (dump_dir(), &o) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = crate::imaging::save(frame, &dir.join("outcome.png"));
    }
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

/// `GRAVESNIP_NO_ANIM=1` closes the overlay at once, like before.
fn anim_disabled() -> bool {
    std::env::var_os("GRAVESNIP_NO_ANIM").is_some()
}

fn start_anim(kind: anim::Kind, area: Area) {
    let dump = STATE.with(|s| {
        let mut b = s.borrow_mut();
        let st = b.as_mut()?;
        st.anim = Some(Anim {
            kind,
            area,
            start: std::time::Instant::now(),
            first_frame: std::cell::Cell::new(false),
        });
        st.drag = Drag::None;
        st.hover = None;
        st.pressed = None;
        st.menu = None;
        st.flyout = None;
        st.live = None;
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
        let Ok(wic) = CoCreateInstance::<_, IWICImagingFactory>(
            &CLSID_WICImagingFactory,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return;
        };
        let Ok(wb) = wic.CreateBitmap(
            width,
            height,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapCacheOnLoad,
        ) else {
            return;
        };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let Ok(rt) = st.factory.CreateWicBitmapRenderTarget(&wb, &props) else {
            return;
        };
        let bp = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let bmp = rt
            .CreateBitmap(
                D2D_SIZE_U {
                    width: w.frame.width,
                    height: w.frame.height,
                },
                Some(w.frame.bgra.as_ptr() as _),
                w.frame.stride,
                &bp,
            )
            .ok();
        render(st, i, &rt, bmp.as_ref(), t);
        let mut px = vec![0u8; (width * height * 4) as usize];
        if wb.CopyPixels(std::ptr::null(), width * 4, &mut px).is_err() {
            return;
        }
        let f = Frame {
            width,
            height,
            stride: width * 4,
            bgra: px,
        };
        let _ = crate::imaging::save(&f, path);
    }
}

// ---------------------------------------------------------------------------
// Input

/// Opens a menu under bar item `anchor`.
fn show_toast(st: &mut State, text: &'static str, kind: ToastKind) {
    st.toast = Some(Toast { text, kind });
    if let Some(w) = st.wins.get(toolbar_win(st)) {
        unsafe {
            SetTimer(Some(w.hwnd), TIMER_TOAST, 3000, None);
        }
    }
}

/// Copies text: to the clipboard normally; in quiet test runs to
/// `copied.txt` in the dump folder instead (the clipboard is shared with
/// the user's desktop).
fn put_text(st: &State, text: &str) -> bool {
    if std::env::var_os("GRAVESNIP_TEST_QUIET").is_some() {
        if let Some(d) = dump_dir() {
            let _ = std::fs::create_dir_all(&d);
            let _ = std::fs::write(d.join("copied.txt"), text);
        }
        return true;
    }
    crate::clipboard::put_text(st.notify, text)
}

/// Colour picker click: copy the colour under `p` in the chosen format.
fn copy_color(st: &mut State, p: Point) {
    let Some(rgb) = pixel_at(st, p) else { return };
    let text = st
        .prefs
        .color_format
        .format((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
    if put_text(st, &text) {
        show_toast(st, tr(S::OvColorCopied), ToastKind::Success);
    } else {
        show_toast(st, tr(S::OvColorCopyFailed), ToastKind::Error);
    }
}

/// Text extractor: copy the selected words, or all of them.
fn copy_text(st: &mut State) {
    if st.words.is_empty() {
        return;
    }
    let rb = st.prefs.remove_line_breaks;
    let text = st
        .words
        .selected_text(rb)
        .unwrap_or_else(|| st.words.all_text(rb));
    if put_text(st, &text) {
        show_toast(st, tr(S::OvTextCopied), ToastKind::Success);
    } else {
        show_toast(st, tr(S::OvTextCopyFailed), ToastKind::Error);
    }
}

fn word_slop(st: &State, p: Point) -> i32 {
    geometry::to_px(4.0, st.wins[win_at(st, p)].mon.dpi)
}

/// OCR results handed from the worker thread to the UI thread.
static OCR_RESULT: std::sync::Mutex<Option<(u64, Option<crate::ocr::Text>)>> =
    std::sync::Mutex::new(None);

/// Text extractor: scan `r` on a worker thread (OCR can take a while and
/// the watchdog wants the UI thread responsive); WM_APP_OCR comes back.
fn start_ocr(st: &mut State, r: Rect) {
    st.ocr_gen += 1;
    st.words = textsel::Words::default();
    st.word_anchor = None;
    st.sel = Some(r);
    let min = geometry::to_px(16.0, st.wins[win_at(st, Point::new(r.left, r.top))].mon.dpi);
    if r.width() < min || r.height() < min {
        st.ocr_busy = false;
        show_toast(st, tr(S::OvTooSmall), ToastKind::Error);
        return;
    }
    let Some(Outcome::Image { frame, .. }) = finish_image(st, r, None) else {
        return;
    };
    st.ocr_busy = true;
    st.toast = None;
    let gen = st.ocr_gen;
    let hwnd = st.wins[toolbar_win(st)].hwnd.0 as isize;
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let t = crate::ocr::recognize(&frame).ok();
        *OCR_RESULT.lock().unwrap() = Some((gen, t));
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd as _)),
                WM_APP_OCR,
                WPARAM(gen as usize),
                LPARAM(0),
            );
        }
    });
}

fn ocr_done(st: &mut State) {
    let Some((gen, text)) = OCR_RESULT.lock().unwrap().take() else {
        return;
    };
    if gen != st.ocr_gen || st.aux != Aux::TextExtractor {
        return;
    }
    st.ocr_busy = false;
    let Some(sel) = st.sel else { return };
    st.words = text
        .map(|t| textsel::Words::from_ocr(&t, Point::new(sel.left, sel.top)))
        .unwrap_or_default();
    if st.words.is_empty() {
        show_toast(st, tr(S::OvNoText), ToastKind::Error);
    } else if st.prefs.auto_copy_text {
        copy_text(st);
    }
}

fn open_menu(st: &mut State, kind: MenuKind) {
    if kind == MenuKind::Mics {
        // Listed afresh each time, like the original's flyout Opening
        // handler; down to one mic, the button is the plain toggle again.
        reload_mics(st);
        if !multi_mic(st) {
            return;
        }
    }
    let anchor_id = kind.anchor();
    let Some((win, anchor)) = bars(st).iter().find_map(|b| {
        b.items
            .iter()
            .find(|x| x.0 == anchor_id)
            .map(|x| (b.win, x.1))
    }) else {
        return;
    };
    let mut items: Vec<(Act, &'static str, &'static str, bool, bool)> = Vec::new();
    // Rows with text known only at run time (device names).
    let mut owned: Vec<(Act, &'static str, String, bool, bool)> = Vec::new();
    match kind {
        MenuKind::Modes => {
            for (m, s) in [
                (Mode::Rectangle, S::ModeRectangle),
                (Mode::Window, S::ModeWindow),
                (Mode::Fullscreen, S::ModeFullscreen),
                (Mode::Freeform, S::ModeFreeform),
            ] {
                if st.req.enabled.contains(m) || st.req.enabled.is_empty() {
                    items.push((Act::Mode(m), glyphs::for_mode(m), tr(s), st.mode == m, true));
                }
            }
        }
        MenuKind::Shapes => {
            for (k, s) in [
                (ShapeKind::Square, S::OvSquare),
                (ShapeKind::Oval, S::OvOval),
                (ShapeKind::Line, S::OvLine),
                (ShapeKind::Arrow, S::OvArrow),
            ] {
                items.push((
                    Act::Shape(k),
                    shape_glyph(k),
                    tr(s),
                    st.tool == InkTool::Shape(k),
                    true,
                ));
            }
        }
        MenuKind::CaptureActions => {
            items.push((Act::Capture, glyphs::CAMERA, tr(S::OvCapture), false, true));
            items.push((Act::SaveTo, glyphs::SAVE, tr(S::OvSaveTo), false, true));
            items.push((Act::CopyOnly, glyphs::COPY, tr(S::OvCopyOnly), false, true));
        }
        MenuKind::Formats => {
            for f in color::Format::ALL {
                items.push((
                    Act::Format(f),
                    "",
                    f.name(),
                    st.prefs.color_format == f,
                    true,
                ));
            }
        }
        MenuKind::TextOptions => {
            let check = |on: bool| if on { glyphs::CHECK } else { " " };
            items.push((
                Act::AutoCopy,
                check(st.prefs.auto_copy_text),
                tr(S::OvAutoCopyText),
                false,
                true,
            ));
            items.push((
                Act::RemoveBreaks,
                check(st.prefs.remove_line_breaks),
                tr(S::OvRemoveLineBreaks),
                false,
                true,
            ));
        }
        MenuKind::Families => {
            let cur = st.prefs.text_family();
            for f in prefs::TEXT_FAMILIES {
                if draw::family_installed(&st.fonts.dw, f) {
                    items.push((Act::Family(f), "", f, f == cur, true));
                }
            }
        }
        MenuKind::Sizes => {
            for (v, label) in prefs::TEXT_SIZES.into_iter().zip(SIZE_LABELS) {
                items.push((Act::Size(v), "", label, st.prefs.text_size == v, true));
            }
        }
        MenuKind::Aligns => {
            let cur = text_align(&st.prefs);
            for (a, s) in [
                (Align::Left, S::OvAlignLeft),
                (Align::Center, S::OvAlignCenter),
                (Align::Right, S::OvAlignRight),
            ] {
                items.push((Act::Align(a), align_glyph(a), tr(s), a == cur, true));
            }
        }
        MenuKind::Mics => {
            // The original's MultiMicrophoneFlyout: a Mute toggle, a
            // separator, then the capture devices as radio items with the
            // chosen one bulleted (drawn by draw::mic_menu_item; `checked`
            // is the mark).
            owned.push((Act::MicMute, "", tr(S::OvMute).into(), !st.rec_mic, true));
            owned.push((Act::Separator, "", String::new(), false, false));
            let pick = picked_mic(st).map(|m| m.id.clone());
            for (i, m) in st.mics.iter().enumerate() {
                owned.push((
                    Act::Mic(i),
                    "",
                    m.name.clone(),
                    pick.as_deref() == Some(m.id.as_str()),
                    true,
                ));
            }
        }
    }
    let items: Vec<(Act, &'static str, String, bool, bool)> = items
        .into_iter()
        .map(|(a, g, l, c, e)| (a, g, l.to_string(), c, e))
        .chain(owned)
        .collect();
    let dpi = st.wins[win].mon.dpi;
    let px = |d: f64| geometry::to_px(d, dpi);
    let text_w = items
        .iter()
        .map(|i| st.fonts.measure(draw::Face::Text, 14.0, &i.2).0 as f64)
        .fold(0.0, f64::max);
    let w = px((12.0 + 28.0 + text_w + 24.0).max(120.0));
    let row = px(36.0);
    // MenuFlyoutSeparator: 1 px with 1 px above and below (WinUI 2.8).
    let sep = px(3.0);
    let row_h = |a: &Act| if *a == Act::Separator { sep } else { row };
    let pad = px(4.0);
    let h = items.iter().map(|i| row_h(&i.0)).sum::<i32>() + 2 * pad;
    let full = Rect::xywh(
        0,
        0,
        st.wins[win].mon.rect.width(),
        st.wins[win].mon.rect.height(),
    );
    let mut x = anchor.left;
    let mut y = anchor.bottom + px(4.0);
    if y + h > full.bottom {
        y = anchor.top - px(4.0) - h;
    }
    // A long list that fits neither below nor above stays on screen.
    y = y.min(full.bottom - h).max(0);
    x = x.min(full.right - w).max(0);
    let rect = Rect::xywh(x, y, w, h);
    let mut top = y + pad;
    let items = items
        .into_iter()
        .map(|(act, glyph, label, checked, enabled)| {
            let rh = row_h(&act);
            let r = Rect::xywh(x + pad, top, w - 2 * pad, rh);
            top += rh;
            MenuItem {
                act,
                glyph,
                label,
                checked,
                enabled,
                rect: r,
            }
        })
        .collect();
    st.flyout = None;
    st.menu = Some(Menu {
        kind,
        win,
        rect,
        items,
    });
}

fn open_flyout(st: &mut State, kind: FlyoutKind) {
    st.fly_focus = None;
    let id = kind.anchor();
    let Some((win, anchor)) = bars(st)
        .iter()
        .find_map(|b| b.items.iter().find(|x| x.0 == id).map(|x| (b.win, x.1)))
    else {
        return;
    };
    let dpi = st.wins[win].mon.dpi;
    let px = |d: f64| geometry::to_px(d, dpi);
    let n = match kind {
        FlyoutKind::Highlighter => prefs::HIGHLIGHTER_COLORS.len(),
        // The last swatch is "no highlight".
        FlyoutKind::TextBg => prefs::HIGHLIGHTER_COLORS.len() + 1,
        FlyoutKind::Pen | FlyoutKind::TextColor => prefs::PEN_COLORS.len(),
    };
    let per_row = 5usize;
    let sw = px(36.0);
    let pad = px(12.0);
    let rows = n.div_ceil(per_row) as i32;
    let (w, h) = if kind.has_slider() {
        (
            pad * 2 + sw * per_row as i32 + px(40.0),
            pad * 3 + sw * rows + px(24.0),
        )
    } else {
        (pad * 2 + sw * per_row as i32, pad * 2 + sw * rows)
    };
    let full = Rect::xywh(
        0,
        0,
        st.wins[win].mon.rect.width(),
        st.wins[win].mon.rect.height(),
    );
    let mut y = anchor.bottom + px(8.0);
    if y + h > full.bottom {
        y = anchor.top - px(8.0) - h;
    }
    let x = (anchor.left + anchor.width() / 2 - w / 2)
        .min(full.right - w)
        .max(0);
    let rect = Rect::xywh(x, y, w, h);
    let swatches = (0..n)
        .map(|i| {
            (
                i,
                Rect::xywh(
                    x + pad + sw * (i % per_row) as i32,
                    y + pad + sw * (i / per_row) as i32,
                    sw,
                    sw,
                ),
            )
        })
        .collect();
    let sy = y + pad * 2 + sw * rows;
    let slider = if kind.has_slider() {
        Rect::xywh(
            x + pad + px(4.0),
            sy,
            sw * per_row as i32 - px(8.0),
            px(24.0),
        )
    } else {
        Rect::default()
    };
    st.menu = None;
    st.flyout = Some(Flyout {
        kind,
        win,
        rect,
        swatches,
        slider,
    });
}

fn toggle_markup(st: &mut State) {
    if st.kind != Kind::Snip {
        return;
    }
    st.prefs.quick_markup = !st.prefs.quick_markup;
    // Using quick markup counts as having seen its tip.
    st.prefs.markup_tip_done = true;
    st.tip = false;
    prefs::save(&st.prefs);
    if !st.prefs.quick_markup && st.phase == Phase::Markup {
        reset_selection(st);
    }
}

fn enter_markup(st: &mut State, r: Rect) {
    st.phase = Phase::Markup;
    st.sel = Some(r);
    st.ink.clear();
    st.live = None;
    st.edit = None;
}

/// Picks a snipping mode from the dropdown.
fn set_mode(st: &mut State, m: Mode) -> Option<Outcome> {
    st.mode = m;
    reset_selection(st);
    if m == Mode::Fullscreen {
        if st.prefs.quick_markup && st.kind == Kind::Snip {
            enter_markup(st, st.vrect);
            return None;
        }
        // Full screen snips right away, all monitors.
        return finish_image(st, st.vrect, None);
    }
    None
}

fn select_tool(st: &mut State, t: InkTool) {
    if t != InkTool::Text {
        finish_edit(st);
    }
    st.tool = t;
    st.menu = None;
    st.flyout = None;
}

/// A click on something that reacts. Returns an outcome if it ends the
/// overlay.
fn activate(st: &mut State, h: Hot) -> Option<Outcome> {
    // Another bar button closes an open menu or flyout and acts in the
    // same click; its own button toggles it below.
    if let Hot::Bar(id) = h {
        if st.flyout.as_ref().is_some_and(|f| f.kind.anchor() != id) {
            st.flyout = None;
        }
        if st.menu.as_ref().is_some_and(|m| m.kind.anchor() != id) {
            st.menu = None;
        }
    }
    match h {
        Hot::Bar(id) => match id {
            Id::Close | Id::Delete | Id::Cancel | Id::RecCancel => return Some(Outcome::Cancelled),
            Id::RecStart => return record_outcome(st),
            Id::RecMic if multi_mic(st) => {
                if st.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Mics) {
                    st.menu = None;
                } else {
                    open_menu(st, MenuKind::Mics);
                }
            }
            Id::RecMic => {
                if st.mic_ok == Some(true) {
                    st.rec_mic = !st.rec_mic;
                }
            }
            Id::RecSystem => st.rec_sys = !st.rec_sys,
            Id::RecTimer => {}
            Id::KindSwitch => {
                if st.kind == Kind::Snip {
                    st.kind = Kind::Record;
                    st.mode = Mode::Rectangle;
                } else {
                    st.kind = Kind::Snip;
                    if st.mode == Mode::RectangleRecord {
                        st.mode = Mode::Rectangle;
                    }
                }
                reset_selection(st);
                start_aux(st);
            }
            Id::ModeDrop => {
                if st.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Modes) {
                    st.menu = None;
                } else {
                    open_menu(st, MenuKind::Modes);
                }
            }
            Id::QuickMarkup => toggle_markup(st),
            Id::Capture => return commit_markup(st, Post::Normal),
            Id::Share => return commit_markup(st, Post::Share),
            Id::CaptureMenu => {
                if st
                    .menu
                    .as_ref()
                    .is_some_and(|m| m.kind == MenuKind::CaptureActions)
                {
                    st.menu = None;
                } else {
                    open_menu(st, MenuKind::CaptureActions);
                }
            }
            Id::Pen | Id::Highlighter => {
                let (t, hl) = if id == Id::Pen {
                    (InkTool::Pen, false)
                } else {
                    (InkTool::Highlighter, true)
                };
                let k = if hl {
                    FlyoutKind::Highlighter
                } else {
                    FlyoutKind::Pen
                };
                if st.tool == t {
                    if st.flyout.as_ref().is_some_and(|f| f.kind == k) {
                        st.flyout = None;
                    } else {
                        open_flyout(st, k);
                    }
                } else {
                    select_tool(st, t);
                }
            }
            Id::Eraser => select_tool(st, InkTool::Eraser),
            Id::Text => select_tool(st, InkTool::Text),
            Id::Bold => {
                st.prefs.text_bold = !st.prefs.text_bold;
                prefs::save(&st.prefs);
            }
            Id::Italic => {
                st.prefs.text_italic = !st.prefs.text_italic;
                prefs::save(&st.prefs);
            }
            Id::Underline => {
                st.prefs.text_underline = !st.prefs.text_underline;
                prefs::save(&st.prefs);
            }
            Id::FontFamily | Id::FontSize | Id::Align => {
                let k = match id {
                    Id::FontFamily => MenuKind::Families,
                    Id::FontSize => MenuKind::Sizes,
                    _ => MenuKind::Aligns,
                };
                if st.menu.as_ref().is_some_and(|m| m.kind == k) {
                    st.menu = None;
                } else {
                    open_menu(st, k);
                }
            }
            Id::TextColor | Id::TextBg => {
                let k = if id == Id::TextColor {
                    FlyoutKind::TextColor
                } else {
                    FlyoutKind::TextBg
                };
                if st.flyout.as_ref().is_some_and(|f| f.kind == k) {
                    st.flyout = None;
                } else {
                    open_flyout(st, k);
                }
            }
            Id::Shapes => {
                if st.menu.as_ref().is_some_and(|m| m.kind == MenuKind::Shapes) {
                    st.menu = None;
                } else {
                    open_menu(st, MenuKind::Shapes);
                }
            }
            Id::ColorPicker => {
                reset_selection(st);
                st.aux = Aux::ColorPicker;
            }
            Id::TextExtractor => {
                reset_selection(st);
                st.aux = Aux::TextExtractor;
                show_toast(st, tr(S::OvDrawRegion), ToastKind::Info);
            }
            Id::Back => {
                reset_selection(st);
                st.aux = Aux::None;
                st.toast = None;
            }
            Id::Format => {
                if st
                    .menu
                    .as_ref()
                    .is_some_and(|m| m.kind == MenuKind::Formats)
                {
                    st.menu = None;
                } else {
                    open_menu(st, MenuKind::Formats);
                }
            }
            Id::Options => {
                if st
                    .menu
                    .as_ref()
                    .is_some_and(|m| m.kind == MenuKind::TextOptions)
                {
                    st.menu = None;
                } else {
                    open_menu(st, MenuKind::TextOptions);
                }
            }
            Id::CopyAll => copy_text(st),
            Id::Undo => {
                finish_edit(st);
                st.ink.undo();
            }
            Id::Redo => {
                finish_edit(st);
                st.ink.redo();
            }
            _ => {}
        },
        Hot::Menu(i) => {
            let act = st
                .menu
                .as_ref()
                .and_then(|m| m.items.get(i))
                .map(|it| it.act);
            st.menu = None;
            match act {
                Some(Act::Mode(m)) => return set_mode(st, m),
                Some(Act::Shape(k)) => select_tool(st, InkTool::Shape(k)),
                Some(Act::Capture) => return commit_markup(st, Post::Normal),
                Some(Act::SaveTo) => return commit_markup(st, Post::SaveTo),
                Some(Act::CopyOnly) => return commit_markup(st, Post::CopyOnly),
                Some(Act::Format(f)) => {
                    st.prefs.color_format = f;
                    prefs::save(&st.prefs);
                }
                Some(Act::AutoCopy) => {
                    st.prefs.auto_copy_text = !st.prefs.auto_copy_text;
                    prefs::save(&st.prefs);
                }
                Some(Act::RemoveBreaks) => {
                    st.prefs.remove_line_breaks = !st.prefs.remove_line_breaks;
                    prefs::save(&st.prefs);
                }
                Some(Act::Family(f)) => {
                    st.prefs.text_family = f.into();
                    prefs::save(&st.prefs);
                }
                Some(Act::Size(v)) => {
                    st.prefs.text_size = v;
                    prefs::save(&st.prefs);
                }
                Some(Act::Align(a)) => {
                    st.prefs.text_align = match a {
                        Align::Left => 0,
                        Align::Center => 1,
                        Align::Right => 2,
                    };
                    prefs::save(&st.prefs);
                }
                Some(Act::MicMute) => st.rec_mic = !st.rec_mic,
                Some(Act::Mic(i)) => {
                    if let Some(m) = st.mics.get(i) {
                        // Remembered like the original's SelectedMicrophoneId.
                        let id = m.id.clone();
                        st.mic_choice = Some(id.clone());
                        // Picking a device means recording from it.
                        st.rec_mic = true;
                        crate::app::update_settings(|s| s.recording.mic_device = Some(id));
                    }
                }
                _ => {}
            }
        }
        Hot::Swatch(i) => {
            if let Some(f) = &st.flyout {
                match f.kind {
                    FlyoutKind::Pen => st.prefs.pen_color = i,
                    FlyoutKind::Highlighter => st.prefs.highlighter_color = i,
                    FlyoutKind::TextColor => st.prefs.text_color = i,
                    FlyoutKind::TextBg => {
                        st.prefs.text_bg = (i < prefs::HIGHLIGHTER_COLORS.len()).then_some(i)
                    }
                }
                prefs::save(&st.prefs);
            }
        }
        Hot::Slider => prefs::save(&st.prefs),
        Hot::TipClose => {
            st.tip = false;
            st.prefs.markup_tip_done = true;
            prefs::save(&st.prefs);
        }
    }
    None
}

/// Test dump (GRAVESNIP_TEST_DUMP): the state a check can assert on, one
/// `key value` per line, one `stroke` line per committed stroke.
fn dump_text(st: &State) -> String {
    let mut o = format!(
        "phase {:?}\ntool {:?}\nflyout {:?}\nmenu {:?}\npen_color {}\npen_width {}\nhighlighter_color {}\nstrokes {}\n",
        st.phase,
        st.tool,
        st.flyout.as_ref().map(|f| f.kind),
        st.menu.as_ref().map(|m| m.kind),
        st.prefs.pen_color,
        st.prefs.pen_width,
        st.prefs.highlighter_color,
        st.ink.strokes.len(),
    );
    o += &format!("focus {:?}\nhover {:?}\n", st.focus, st.hover);
    // Recording bar audio choices.
    o += &format!(
        "rec_mic {}\nrec_sys {}\nmics {}\nmic_menu {}\nmic_choice {}\nmic_picked {}\nsettings_mic_device {}\n",
        st.rec_mic,
        st.rec_sys,
        st.mics
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>()
            .join("|"),
        st.menu
            .as_ref()
            .filter(|m| m.kind == MenuKind::Mics)
            .map(|m| {
                m.items
                    .iter()
                    .filter(|it| it.act != Act::Separator)
                    .map(|it| {
                        let mark = if it.checked || it.glyph == glyphs::CHECK {
                            "*"
                        } else {
                            ""
                        };
                        format!("{mark}{}", it.label)
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .unwrap_or_default(),
        st.mic_choice.as_deref().unwrap_or("-"),
        picked_mic(st).map(|m| m.id.as_str()).unwrap_or("-"),
        crate::app::settings()
            .recording
            .mic_device
            .as_deref()
            .unwrap_or("-"),
    );
    // Where things are (window client px), so tests can click them.
    for b in bars(st) {
        for (id, r) in &b.items {
            o += &format!(
                "item {id:?} {} {} {} {}\n",
                r.left, r.top, r.right, r.bottom
            );
        }
    }
    if let Some(m) = &st.menu {
        for (i, it) in m.items.iter().enumerate() {
            let r = &it.rect;
            o += &format!(
                "menu_item {i} {} {} {} {} {}\n",
                r.left, r.top, r.right, r.bottom, it.label
            );
        }
    }
    for s in &st.ink.strokes {
        o += &match s {
            Stroke::Free {
                pts,
                color,
                width,
                highlighter,
            } => format!(
                "stroke free color {color:08X} width {width} highlighter {highlighter} points {}\n",
                pts.len()
            ),
            Stroke::Shape {
                kind, color, width, ..
            } => {
                format!("stroke shape {kind:?} color {color:08X} width {width}\n")
            }
            Stroke::Text { text, .. } => format!("stroke text {text:?}\n"),
        };
    }
    o
}

fn new_stroke(st: &State, p: Point) -> Option<Stroke> {
    let dpi = st.wins[win_at(st, p)].mon.dpi as f32 / 96.0;
    let q = (p.x as f32, p.y as f32);
    match st.tool {
        InkTool::Pen => Some(Stroke::Free {
            pts: vec![q],
            color: 0xFF00_0000 | st.prefs.pen_rgb(),
            width: st.prefs.pen_width * dpi,
            highlighter: false,
        }),
        InkTool::Highlighter => Some(Stroke::Free {
            pts: vec![q],
            color: style::argb(0.5, st.prefs.highlighter_rgb()),
            width: st.prefs.highlighter_width * dpi,
            highlighter: true,
        }),
        InkTool::Shape(kind) => Some(Stroke::Shape {
            kind,
            a: q,
            b: q,
            color: 0xFF00_0000 | st.prefs.pen_rgb(),
            width: st.prefs.pen_width.max(2.0) * dpi,
        }),
        InkTool::Eraser | InkTool::Text => None,
    }
}

fn erase_tolerance(st: &State, p: Point) -> f32 {
    geometry::to_px(6.0, st.wins[win_at(st, p)].mon.dpi) as f32
}

fn on_down(hwnd: HWND, p: Point) -> Option<(HWND, Outcome)> {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let st = b.as_mut()?;
        st.cur = p;
        st.focus = None;
        st.kbd = false;
        st.fly_focus = None;
        if let Some(h) = hot_at(st, p) {
            st.pressed = Some(h);
            st.hint = None;
            if h == Hot::Slider {
                st.drag = Drag::Slider;
                set_slider(st, p);
                unsafe {
                    SetCapture(hwnd);
                }
            }
            invalidate_all(st);
            return None;
        }
        if on_chrome(st, p) {
            return None;
        }
        // A press outside an open menu or flyout closes it and then acts
        // as if nothing was open (draws, selects, resizes), so a stroke
        // starts with the colour just picked. Only where a single click
        // would end the overlay (window and full screen snips, the colour
        // picker) does the press just close it.
        if st.menu.is_some() || st.flyout.is_some() {
            st.menu = None;
            st.flyout = None;
            invalidate_all(st);
            let ends = st.phase == Phase::Select
                && (st.aux == Aux::ColorPicker
                    || (st.aux == Aux::None
                        && matches!(sel_mode(st), Mode::Window | Mode::Fullscreen)));
            if ends {
                return None;
            }
        }
        unsafe {
            SetCapture(hwnd);
        }
        st.last = p;
        if st.phase == Phase::Markup {
            let sel = st.sel?;
            let tol = geometry::to_px(D::GRIP_TOLERANCE + 4.0, st.wins[win_at(st, p)].mon.dpi);
            let g = geometry::hit_grip(&sel, p, tol);
            let grip = !matches!(g, Grip::None | Grip::Move);
            if st.tool == InkTool::Text && !grip && sel.contains(p) {
                unsafe {
                    let _ = ReleaseCapture();
                }
                text_click(st, p);
                invalidate_all(st);
                return None;
            }
            finish_edit(st);
            if grip {
                st.drag = Drag::Grip(g);
            } else if sel.contains(p) {
                if st.tool == InkTool::Eraser {
                    st.drag = Drag::Erase;
                    let tol = erase_tolerance(st, p);
                    st.ink.erase_at((p.x as f32, p.y as f32), tol);
                } else {
                    st.live = new_stroke(st, p);
                    st.drag = Drag::Ink;
                }
            } else {
                st.drag = Drag::New;
                st.start = p;
            }
            invalidate_all(st);
            return None;
        }
        if st.aux == Aux::ColorPicker {
            copy_color(st, p);
            invalidate_all(st);
            return None;
        }
        if st.aux == Aux::TextExtractor {
            if let Some(i) = st
                .sel
                .filter(|r| r.contains(p))
                .and_then(|_| st.words.word_at(p, word_slop(st, p)))
            {
                st.drag = Drag::Words;
                st.word_anchor = Some(i);
                st.words.select(i, i);
                invalidate_all(st);
                return None;
            }
        }
        match sel_mode(st) {
            Mode::Freeform => {
                st.drag = Drag::Freeform;
                st.path = vec![p];
            }
            Mode::Window | Mode::Fullscreen => {}
            _ => {
                let tol = geometry::to_px(D::GRIP_TOLERANCE, st.wins[0].mon.dpi);
                let g = st
                    .sel
                    .map(|r| geometry::hit_grip(&r, p, tol))
                    .unwrap_or(Grip::None);
                if g != Grip::None && st.kind == Kind::Record {
                    st.drag = Drag::Grip(g);
                } else {
                    st.drag = Drag::New;
                    st.start = p;
                }
            }
        }
        invalidate_all(st);
        None
    })
}

fn on_move(p: Point) {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else { return };
        let prev_hover = st.hover;
        st.hover = if st.drag == Drag::None || st.drag == Drag::Slider {
            hot_at(st, p)
        } else {
            None
        };
        if st.hover != prev_hover {
            hint_hover(st);
        }
        let moved = p != st.cur;
        if moved {
            st.kbd = false;
            st.fly_focus = None;
        }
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
                    let n = if g == Grip::Move {
                        n.clamp_move(&st.vrect)
                    } else {
                        n.intersect(&st.vrect)
                    };
                    if n.width() >= 2 && n.height() >= 2 {
                        st.sel = Some(n);
                    }
                }
                st.last = p;
            }
            Drag::Ink => {
                let q = (p.x as f32, p.y as f32);
                match &mut st.live {
                    Some(Stroke::Free { pts, .. }) => {
                        if pts.last() != Some(&q) {
                            pts.push(q);
                        }
                    }
                    Some(Stroke::Shape { b, .. }) => *b = q,
                    Some(Stroke::Text { .. }) | None => {}
                }
            }
            Drag::Erase => {
                let tol = erase_tolerance(st, p);
                st.ink.erase_at((p.x as f32, p.y as f32), tol);
            }
            Drag::Slider => set_slider(st, p),
            Drag::Words => {
                if let (Some(a), Some(i)) = (st.word_anchor, st.words.word_at(p, word_slop(st, p)))
                {
                    st.words.select(a, i);
                }
            }
            _ => {}
        }
        if moved || prev_hover != st.hover {
            invalidate_all(st);
        }
    });
}

fn on_up(p: Point, t_up: std::time::Instant) -> Option<(HWND, Outcome)> {
    unsafe {
        let _ = ReleaseCapture();
    }
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let st = b.as_mut()?;
        release(st, p, t_up)
    })
}

/// Ends a press or a drag at `p` (mouse up, or Enter when selecting with
/// the keyboard).
fn release(st: &mut State, p: Point, t_up: std::time::Instant) -> Option<(HWND, Outcome)> {
    st.cur = p;
    let drag = std::mem::replace(&mut st.drag, Drag::None);
    if let Some(h) = st.pressed.take() {
        let out = if hot_at(st, p) == Some(h) || h == Hot::Slider {
            activate(st, h)
        } else {
            None
        };
        invalidate_all(st);
        return out.map(|o| (st.notify, stamp(o, t_up)));
    }
    if st.phase == Phase::Markup {
        match drag {
            Drag::Ink => {
                if let Some(s) = st.live.take() {
                    let empty = matches!(&s, Stroke::Shape { a, b, .. } if (a.0 - b.0).abs() < 2.0 && (a.1 - b.1).abs() < 2.0);
                    if !empty {
                        st.ink.add(s);
                    }
                }
            }
            Drag::New => {
                let r = Rect::from_drag(st.start, p).intersect(&st.vrect);
                if r.width() >= 2 && r.height() >= 2 {
                    st.sel = Some(r);
                }
            }
            _ => {}
        }
        invalidate_all(st);
        return None;
    }
    if st.aux == Aux::TextExtractor {
        if drag == Drag::New {
            let r = Rect::from_drag(st.start, p).intersect(&st.vrect);
            if r.width() >= 2 && r.height() >= 2 {
                start_ocr(st, r);
            }
        }
        invalidate_all(st);
        return None;
    }
    if st.aux == Aux::ColorPicker {
        return None;
    }
    let markup = st.prefs.quick_markup && st.kind == Kind::Snip;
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
        (Mode::Window, _) => match picked_window(st) {
            Some(r) if markup => {
                enter_markup(st, r);
                None
            }
            Some(r) => finish_image(st, r, None),
            None => None,
        },
        (Mode::Fullscreen, _) => {
            let r = st
                .wins
                .iter()
                .find(|w| w.mon.rect.contains(p))
                .map(|w| w.mon.rect);
            match r {
                Some(r) if markup => {
                    enter_markup(st, r);
                    None
                }
                Some(r) => finish_image(st, r, None),
                None => None,
            }
        }
        (_, Drag::New) => {
            let r = Rect::from_drag(st.start, p).intersect(&st.vrect);
            if r.width() < 2 || r.height() < 2 {
                None
            } else if st.kind == Kind::Record {
                // The area stays, with handles, and the recording bar
                // takes the capture bar's place; Start records.
                st.sel = Some(r);
                st.toast = None;
                load_mics(st);
                None
            } else if markup {
                enter_markup(st, r);
                None
            } else {
                finish_image(st, r, None)
            }
        }
        _ => None,
    };
    if out.is_none() && st.mode == Mode::Freeform {
        st.path.clear();
    }
    match out {
        Some(o) => Some((st.notify, stamp(o, t_up))),
        None => {
            invalidate_all(st);
            None
        }
    }
}

/// Buttons Tab visits, in bar order: enabled, not separators.
fn focus_items(st: &State) -> Vec<Id> {
    bars(st)
        .iter()
        .flat_map(|b| layout::focusable(&b.items))
        .filter(|id| match id {
            Id::Undo => st.ink.can_undo(),
            Id::Redo => st.ink.can_redo(),
            Id::CopyAll => !st.words.is_empty(),
            _ => true,
        })
        .collect()
}

/// Modes where the keyboard can draw a selection (the original's
/// keyboard snipping: rectangle, and the text extractor) or pick a colour.
fn keyboard_mode(st: &State) -> bool {
    st.aux == Aux::ColorPicker
        || matches!(
            sel_mode(st),
            Mode::Rectangle | Mode::RectangleRecord | Mode::Freeform
        )
}

/// Keyboard navigation: menus, Tab focus, the focused button, and the
/// canvas (arrow keys, Enter, Space). Some(outcome) if the key was used.
fn nav_key(st: &mut State, vk: u16, ctrl: bool, shift: bool) -> Option<Option<Outcome>> {
    const TAB: u16 = 0x09;
    const ENTER: u16 = 0x0D;
    const SPACE: u16 = 0x20;
    if st.flyout.is_some() {
        if let Some(o) = flyout_key(st, vk) {
            return Some(o);
        }
    }
    // An open menu: Up/Down move the highlight, Enter/Space pick, Tab
    // closes it and moves on.
    if let Some(m) = &st.menu {
        let enabled: Vec<usize> = m
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.enabled)
            .map(|(i, _)| i)
            .collect();
        let cur = match st.hover {
            Some(Hot::Menu(i)) => enabled.iter().position(|x| *x == i),
            _ => None,
        };
        match vk {
            keys::VK_UP | keys::VK_DOWN => {
                let n = enabled.len();
                if n > 0 {
                    let j = match (cur, vk == keys::VK_DOWN) {
                        (None, true) => 0,
                        (None, false) => n - 1,
                        (Some(c), true) => (c + 1) % n,
                        (Some(c), false) => (c + n - 1) % n,
                    };
                    st.hover = Some(Hot::Menu(enabled[j]));
                }
                return Some(None);
            }
            ENTER | SPACE => {
                if let Some(Hot::Menu(i)) = st.hover {
                    return Some(activate(st, Hot::Menu(i)));
                }
                return Some(None);
            }
            TAB => st.menu = None,
            _ => return None,
        }
    }
    if vk == TAB && !ctrl {
        // Tab cancels a keyboard selection in progress.
        if st.drag == Drag::New && st.kbd {
            st.drag = Drag::None;
        }
        let items = focus_items(st);
        // Stops: the canvas, then each button; Shift+Tab goes back.
        let n = items.len() + 1;
        let cur = st
            .focus
            .and_then(|f| items.iter().position(|x| *x == f))
            .map(|i| i + 1)
            .unwrap_or(0);
        let next = keys::tab(Some(cur), n, shift).unwrap_or(0);
        st.focus = (next > 0).then(|| items[next - 1]);
        st.flyout = None;
        st.hint = None;
        return Some(None);
    }
    if let Some(id) = st.focus {
        let items = focus_items(st);
        if let Some(i) = items.iter().position(|x| *x == id) {
            match vk {
                ENTER | SPACE => {
                    let o = activate(st, Hot::Bar(id));
                    // A menu opened from the keyboard highlights its
                    // current (or first) entry.
                    if let Some(f) = &st.flyout {
                        let n = f.swatches.len().max(1);
                        st.fly_focus = Some(Hot::Swatch(flyout_sel(st, f.kind).min(n - 1)));
                    }
                    if let Some(m) = &st.menu {
                        let pick = m
                            .items
                            .iter()
                            .position(|it| it.enabled && it.checked && it.act != Act::MicMute)
                            .or_else(|| m.items.iter().position(|it| it.enabled));
                        st.hover = pick.map(Hot::Menu);
                    }
                    if !focus_items(st).contains(&id) {
                        st.focus = focus_items(st).first().copied();
                    }
                    return Some(o);
                }
                keys::VK_LEFT | keys::VK_RIGHT => {
                    let n = items.len();
                    let j = if vk == keys::VK_RIGHT {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    };
                    st.focus = Some(items[j]);
                    return Some(None);
                }
                _ => return None,
            }
        }
        st.focus = None;
    }
    // The canvas.
    let has_sel = st.sel.is_some()
        && st.drag == Drag::None
        && st.edit.is_none()
        && (st.phase == Phase::Markup || st.kind == Kind::Record);
    if let Some(d) = keys::arrow(vk, ctrl) {
        if has_sel {
            // Arrows move the selection; Shift+arrows resize it.
            let sel = st.sel?;
            st.sel = Some(keys::nudge(&sel, d, shift, &st.vrect, 2));
            return Some(None);
        }
        let window_mode = st.phase == Phase::Select
            && st.aux == Aux::None
            && st.kind == Kind::Snip
            && st.mode == Mode::Window;
        if window_mode {
            // Arrows walk the windows, top first: Right/Down next,
            // Left/Up back. The first press picks the one under the pointer.
            let list = pickable_windows(st);
            if list.is_empty() {
                return Some(None);
            }
            let here = st.windows.iter().position(|(_, r)| r.contains(st.cur));
            let cur = if st.kbd { st.win_pick.or(here) } else { here };
            let pos = cur.and_then(|c| list.iter().position(|x| *x == c));
            let fwd = matches!(vk, keys::VK_RIGHT | keys::VK_DOWN);
            let n = list.len();
            let j = match pos {
                None => 0,
                Some(p) if !st.kbd => p,
                Some(p) if fwd => (p + 1) % n,
                Some(p) => (p + n - 1) % n,
            };
            st.kbd = true;
            st.win_pick = Some(list[j]);
            return Some(None);
        }
        if st.phase == Phase::Select && keyboard_mode(st) {
            st.kbd = true;
            st.cur = keys::move_point(st.cur, d, &st.vrect);
            if st.drag == Drag::Freeform {
                st.path.push(st.cur);
            }
            return Some(None);
        }
        return None;
    }
    if vk == ENTER && record_ready(st) && st.drag == Drag::None {
        // Enter on a drawn recording area starts the recording (Space
        // draws a new area, below).
        return Some(record_outcome(st));
    }
    if (vk == ENTER || vk == SPACE)
        && st.phase == Phase::Select
        && st.aux == Aux::None
        && st.kind == Kind::Snip
        && st.mode == Mode::Window
    {
        // Enter or Space takes the picked window (or the one under the
        // pointer).
        let p = st.cur;
        return Some(release(st, p, std::time::Instant::now()).map(|(_, o)| o));
    }
    if (vk == ENTER || vk == SPACE)
        && st.phase == Phase::Select
        && st.aux == Aux::None
        && sel_mode(st) == Mode::Freeform
    {
        // Freeform: Enter or Space starts drawing at the pointer, arrows
        // draw, Enter closes the shape and takes it, Space starts over.
        if st.drag == Drag::Freeform && st.kbd {
            if vk == SPACE {
                st.path = vec![st.cur];
                return Some(None);
            }
            let p = st.cur;
            return Some(release(st, p, std::time::Instant::now()).map(|(_, o)| o));
        }
        st.kbd = true;
        st.drag = Drag::Freeform;
        st.path = vec![st.cur];
        return Some(None);
    }
    if (vk == ENTER || vk == SPACE) && st.phase == Phase::Select && keyboard_mode(st) {
        if st.aux == Aux::ColorPicker {
            copy_color(st, st.cur);
            return Some(None);
        }
        if st.drag == Drag::New && st.kbd {
            if vk == SPACE {
                // Space starts again at the pointer.
                st.start = st.cur;
                return Some(None);
            }
            let p = st.cur;
            return Some(release(st, p, std::time::Instant::now()).map(|(_, o)| o));
        }
        st.kbd = true;
        st.drag = Drag::New;
        st.start = st.cur;
        return Some(None);
    }
    None
}

fn stamp(mut o: Outcome, t_up: std::time::Instant) -> Outcome {
    if let Outcome::Image { t_release, .. } = &mut o {
        *t_release = t_up;
    }
    o
}

/// A modifier held on the keyboard. Hidden-desktop tests (a fixed test
/// frame) drive the overlay with posted keys only; the real keyboard, which
/// someone may be using on the visible desktop, must not change them.
fn real_key_down(vk: VIRTUAL_KEY) -> bool {
    static POSTED_ONLY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *POSTED_ONLY.get_or_init(|| std::env::var_os("GRAVESNIP_TEST_FRAME").is_some()) {
        return false;
    }
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

fn on_key(vk: u16, down: bool) -> Option<(HWND, Outcome)> {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let st = b.as_mut()?;
        if vk == VK_CONTROL.0 || vk == VK_LCONTROL.0 || vk == VK_RCONTROL.0 {
            st.ctrl = down;
            return None;
        }
        if vk == VK_SHIFT.0 || vk == VK_LSHIFT.0 || vk == VK_RSHIFT.0 {
            st.shift = down;
            return None;
        }
        if !down {
            return None;
        }
        let ctrl = st.ctrl || real_key_down(VK_CONTROL);
        let mut out = None;
        let menus = st.menu.is_some() || st.flyout.is_some();
        if st.edit.is_some() && !(menus && vk == VK_ESCAPE.0) && edit_key(st, vk, ctrl) {
            invalidate_all(st);
            return None;
        }
        let shift = st.shift || real_key_down(VK_SHIFT);
        if let Some(o) = nav_key(st, vk, ctrl, shift) {
            invalidate_all(st);
            return o.map(|o| (st.notify, o));
        }
        if vk == VK_ESCAPE.0 {
            if st.menu.is_some() || st.flyout.is_some() {
                st.menu = None;
                st.flyout = None;
            } else {
                out = Some(Outcome::Cancelled);
            }
        } else if st.phase == Phase::Markup && st.drag == Drag::None {
            match (ctrl, vk) {
                (_, 0x0D) => out = commit_markup(st, Post::Normal),
                (true, 0x53) => out = commit_markup(st, Post::SaveTo),
                (true, 0x43) => out = commit_markup(st, Post::CopyOnly),
                (true, 0x42) => select_tool(st, InkTool::Pen),
                (true, 0x48) => select_tool(st, InkTool::Highlighter),
                (true, 0x45) => select_tool(st, InkTool::Eraser),
                (true, 0x5A) => {
                    finish_edit(st);
                    st.ink.undo();
                }
                (true, 0x59) => {
                    finish_edit(st);
                    st.ink.redo();
                }
                _ => {}
            }
        } else if st.aux == Aux::TextExtractor && ctrl && vk == 0x43 {
            copy_text(st);
        } else if st.aux == Aux::TextExtractor && ctrl && vk == 0x41 {
            st.words.select_all();
        } else if ctrl && vk == 0x45 && st.aux == Aux::None {
            toggle_markup(st);
        }
        invalidate_all(st);
        out.map(|o| (st.notify, o))
    })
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
        // Monitors added, removed or rescaled: the frames and window rects
        // are stale. Close (once: every overlay window gets these) and let
        // the resident decide whether to reopen. Not while the capture
        // animation runs; its outcome has already been delivered.
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let open = STATE.with(|s| {
                let b = s.try_borrow().ok()?;
                let st = b.as_ref()?;
                st.anim.is_none().then(|| (st.notify, st.req.clone()))
            });
            if let Some((notify, req)) = open {
                done(notify, Outcome::DisplayChanged { req });
            }
            LRESULT(0)
        }
        WM_APP_TEST_DUMP => {
            if let Some(dir) = dump_dir() {
                STATE.with(|s| {
                    if let Some(st) = s.borrow().as_ref() {
                        for i in 0..st.wins.len() {
                            dump_png(st, i, None, &dir.join(format!("state-{}-{i}.png", wp.0)));
                        }
                        let _ =
                            std::fs::write(dir.join(format!("state-{}.txt", wp.0)), dump_text(st));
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
                if on_chrome(st, p) {
                    return Some(IDC_ARROW);
                }
                let grip_cursor = |g: Grip| match g {
                    Grip::N | Grip::S => Some(IDC_SIZENS),
                    Grip::E | Grip::W => Some(IDC_SIZEWE),
                    Grip::NE | Grip::SW => Some(IDC_SIZENESW),
                    Grip::NW | Grip::SE => Some(IDC_SIZENWSE),
                    Grip::Move => Some(IDC_SIZEALL),
                    Grip::None => None,
                };
                if st.phase == Phase::Markup && st.drag == Drag::None {
                    if let Some(sel) = st.sel {
                        let tol = geometry::to_px(
                            D::GRIP_TOLERANCE + 4.0,
                            st.wins[win_at(st, p)].mon.dpi,
                        );
                        let g = geometry::hit_grip(&sel, p, tol);
                        if !matches!(g, Grip::Move | Grip::None) {
                            return grip_cursor(g);
                        }
                        if sel.contains(p) {
                            return Some(match st.tool {
                                InkTool::Eraser => IDC_HAND,
                                InkTool::Text => IDC_IBEAM,
                                _ => IDC_CROSS,
                            });
                        }
                    }
                }
                if st.kind == Kind::Record && st.drag == Drag::None {
                    if let Some(sel) = st.sel {
                        if let Some(c) = grip_cursor(geometry::hit_grip(
                            &sel,
                            p,
                            geometry::to_px(D::GRIP_TOLERANCE, st.wins[0].mon.dpi),
                        )) {
                            return Some(c);
                        }
                    }
                }
                Some(IDC_CROSS)
            });
            SetCursor(Some(
                LoadCursorW(None, cur.unwrap_or(IDC_CROSS)).unwrap_or_default(),
            ));
            LRESULT(1)
        }
        // The closing animation ignores input; a new activation replaces it.
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_KEYDOWN | WM_KEYUP
        | WM_CHAR
            if is_animating() =>
        {
            LRESULT(0)
        }
        WM_APP_OCR => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    ocr_done(st);
                    invalidate_all(st);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_HINT => {
            let _ = KillTimer(Some(hwnd), TIMER_HINT);
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    if let Some(Hot::Bar(id)) = st.hover {
                        if st.pressed.is_none() {
                            st.hint = Some(id);
                            invalidate_all(st);
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_MICS => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    if st.mic_ok.is_some()
                        && crate::recorder::mic_generation() != st.mic_gen
                        && reload_mics(st)
                    {
                        invalidate_all(st);
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_TOAST => {
            let _ = KillTimer(Some(hwnd), TIMER_TOAST);
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.toast = None;
                    invalidate_all(st);
                }
            });
            LRESULT(0)
        }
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
            on_move(lparam_point(hwnd, lp));
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some((n, o)) = on_down(hwnd, lparam_point(hwnd, lp)) {
                done(n, o);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let t_up = std::time::Instant::now();
            if let Some((n, o)) = on_up(lparam_point(hwnd, lp), t_up) {
                done(n, o);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            // Right click cancels a drag in progress, like the original.
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    if st.drag == Drag::Ink {
                        st.live = None;
                    }
                    if st.phase == Phase::Select {
                        st.path.clear();
                    }
                    st.drag = Drag::None;
                    invalidate_all(st);
                }
            });
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_KEYDOWN | WM_KEYUP => {
            if let Some((n, o)) = on_key(wp.0 as u16, msg == WM_KEYDOWN) {
                done(n, o);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            on_char(wp.0 as u32);
            LRESULT(0)
        }
        WM_ACTIVATEAPP => LRESULT(0),
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[allow(dead_code)]
pub fn shown_ms() -> Option<f64> {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|st| st.shown_at.elapsed().as_secs_f64() * 1000.0)
    })
}
