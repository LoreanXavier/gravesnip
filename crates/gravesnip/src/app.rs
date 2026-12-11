//! The resident process: one hidden window that receives forwarded
//! launches, owns the clipboard, and drives overlay, toast and save.

use crate::capture::{self, Capturer, Frame};
use crate::clipboard;
use crate::instance::{self, Forwarded, InstanceLock};
use crate::metrics;
use crate::overlay::{self, Kind, Outcome, Post, WM_APP_OVERLAY_DONE};
use crate::registration;
use crate::toast::{self, WM_APP_TOAST_CLICK};
use gravesnip_core::settings::{Settings, Theme};
use gravesnip_core::uri::{self, Mode, ModeSet, Request, Status};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI8, AtomicU64, Ordering};
use std::sync::Mutex;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_FORWARD: u32 = WM_APP + 1;
pub const WM_APP_SETTINGS: u32 = WM_APP + 2;
/// SHChangeNotifyRegister: the shell announced an association change.
const WM_APP_ASSOC: u32 = WM_APP + 40;
/// The lost-default notification: wParam 1 = Fix, 2 = Don't ask again.
pub const WM_APP_HANDLER_TOAST: u32 = WM_APP + 41;
const TIMER_HEARTBEAT: usize = 1;
const TIMER_DELAY: usize = 2;
const TIMER_HANDLER: usize = 3;
const TIMER_HANDLER_HOURLY: usize = 4;

static WATCH: Mutex<Option<gravesnip_core::handler::Watch>> = Mutex::new(None);

static QUEUE: Mutex<VecDeque<Forwarded>> = Mutex::new(VecDeque::new());
static RESIDENT: AtomicU64 = AtomicU64::new(0);
static THEME: AtomicI8 = AtomicI8::new(-1);
pub static HEARTBEAT: AtomicU64 = AtomicU64::new(0);
pub static OVERLAY_OPEN: AtomicBool = AtomicBool::new(false);

pub fn theme_override() -> Option<bool> {
    match THEME.load(Ordering::Relaxed) {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// A capture started through the launch API waits for its answer here.
struct ApiCall {
    redirect: Option<String>,
    correlation: String,
    #[allow(dead_code)] // kept for video launch-API replies
    video: bool,
}

struct App {
    hwnd: HWND,
    capturer: Option<Capturer>,
    api: Option<ApiCall>,
    pending: Option<(overlay::Request, u64)>,
    captures: Vec<PathBuf>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

pub fn local_app_data() -> PathBuf {
    known_folder(&FOLDERID_LocalAppData).unwrap_or_else(std::env::temp_dir)
}

/// Root for everything we write (settings, temp, share, metrics, prefs).
/// `GRAVESNIP_DATA_DIR`, then a portable.txt next to the exe, then
/// `%LOCALAPPDATA%\gravesnip`. Resolved once per process.
pub fn data_dir() -> PathBuf {
    static D: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        let exe = std::env::current_exe().ok();
        gravesnip_core::settings::data_dir(
            std::env::var_os("GRAVESNIP_DATA_DIR")
                .map(PathBuf::from)
                .as_deref(),
            exe.as_deref().and_then(std::path::Path::parent),
            &local_app_data(),
        )
    })
    .clone()
}

/// Moves the data folder of the app's old name over, before anything reads
/// or creates the data folder (see `legacy`). A test instance
/// (GRAVESNIP_INSTANCE) only does so with a data folder override, whose old
/// folder is its sibling, so test runs never reach the real profile.
pub fn migrate_legacy_data() {
    let test_instance = std::env::var_os("GRAVESNIP_INSTANCE").is_some();
    let data_override = std::env::var_os("GRAVESNIP_DATA_DIR").is_some_and(|d| !d.is_empty());
    if !test_instance || data_override {
        crate::legacy::migrate_data(&data_dir(), crate::legacy::old_resident_running());
    }
}

pub fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

pub fn screenshots_dir(s: &Settings) -> PathBuf {
    s.screenshot_folder
        .clone()
        .or_else(|| known_folder(&FOLDERID_Screenshots))
        .or_else(|| known_folder(&FOLDERID_Pictures).map(|p| p.join("Screenshots")))
        .unwrap_or_else(std::env::temp_dir)
}

pub fn recordings_dir(s: &Settings) -> PathBuf {
    s.recording_folder
        .clone()
        .or_else(|| known_folder(&FOLDERID_Videos).map(|p| p.join("Screen Recordings")))
        .unwrap_or_else(std::env::temp_dir)
}

/// File name in the original's pattern: "Screenshot 2026-12-10 064512.png".
pub fn timestamp_name(prefix: &str, ext: &str) -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{prefix} {:04}-{:02}-{:02} {:02}{:02}{:02}.{ext}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn unique(dir: &std::path::Path, name: &str) -> PathBuf {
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

pub fn run(first: Forwarded, lock: InstanceLock) {
    // A test resident (GRAVESNIP_INSTANCE) must not touch the user's data
    // or repoint the user's handler registration at a test build.
    let test_instance = std::env::var_os("GRAVESNIP_INSTANCE").is_some();
    migrate_legacy_data();
    let settings_path = data_dir().join("settings.json");
    let settings = Settings::load(&settings_path);
    apply_theme(&settings);
    // Keep the handler keys pointing at this exe (it may have moved or been
    // updated) and the sign-in entry in line with the setting.
    if !test_instance {
        // Repair a missing or dangling registration, or migrate the old
        // name's, but never take ours over from another copy that still
        // exists (dev and test builds must not steal the hotkey from the
        // installed one).
        if registration::registration_is_dangling() {
            if let Ok(exe) = std::env::current_exe() {
                if let Ok(m) = crate::legacy::migrate_registration_at(HKEY_CURRENT_USER, &exe) {
                    // A Default apps choice of the old name keeps working
                    // through its alias, so there is nothing to prompt for.
                    crate::legacy::log_registration(&data_dir(), &m);
                }
            }
        }
        // Names the registered copy, never a dev or portable copy that
        // happens to run (see registration::set_start_at_login).
        registration::set_start_at_login(settings.start_at_login);
    }
    // The installed copy cleans up what an update set aside, unless a
    // setup is running now (those files are its rollback copies).
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(std::path::Path::to_path_buf))
        .filter(|d| d.file_name().is_some_and(|n| n == registration::APP_NAME))
        .filter(|_| !instance::setup_running())
    {
        crate::install::clean_leftovers(&dir);
    }
    // The setup window is its own first-run prompt.
    let interactive = !test_instance
        && !matches!(
            first.args.first().map(String::as_str),
            Some("--background" | "--setup-done")
        );
    *SETTINGS.lock().unwrap() = Some((settings, settings_path));
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("gravesnip.resident"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        overlay::register_class();
        crate::editor::register_class();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("gravesnip.resident"),
            w!("gravesnip"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .expect("resident window");
        RESIDENT.store(hwnd.0 as u64, Ordering::SeqCst);
        // Warm everything the hot path needs before the first hotkey.
        let capturer = Capturer::new().ok();
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                hwnd,
                capturer,
                api: None,
                pending: None,
                captures: Vec::new(),
            })
        });
        let _ = SetTimer(Some(hwnd), TIMER_HEARTBEAT, 500, None);
        crate::watchdog::start();
        crate::update::start();
        start_handler_watch(hwnd);
        instance::serve(|m| {
            QUEUE.lock().unwrap().push_back(m);
            let h = HWND(RESIDENT.load(Ordering::SeqCst) as _);
            let _ = PostMessageW(Some(h), WM_APP_FORWARD, WPARAM(0), LPARAM(0));
        });
        QUEUE.lock().unwrap().push_back(first);
        if interactive {
            crate::ui::run(crate::ui::handler::maybe_show_first_run);
        } else {
            // Signed in: get XAML ready in the background so the first
            // window opens fast; nothing is shown.
            crate::ui::prewarm();
        }
        let _ = PostMessageW(Some(hwnd), WM_APP_FORWARD, WPARAM(0), LPARAM(0));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if crate::editor::pre_translate(&msg) {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        clipboard::render_all(hwnd);
    }
    drop(lock);
}

fn apply_theme(s: &Settings) {
    THEME.store(
        match s.theme {
            Theme::System => -1,
            Theme::Light => 0,
            Theme::Dark => 1,
        },
        Ordering::Relaxed,
    );
}

/// Queues a command for the resident thread, as if a second launch had
/// forwarded it. Safe from any thread.
pub fn post(args: Vec<String>) {
    QUEUE.lock().unwrap().push_back(Forwarded {
        args,
        cwd: String::new(),
        t0: metrics::qpc(),
    });
    unsafe {
        let _ = PostMessageW(Some(resident_hwnd()), WM_APP_FORWARD, WPARAM(0), LPARAM(0));
    }
}

fn mode_from_name(n: &str) -> Mode {
    match n {
        "window" => Mode::Window,
        "freeform" => Mode::Freeform,
        "fullscreen" => Mode::Fullscreen,
        _ => Mode::Rectangle,
    }
}

fn dispatch(m: Forwarded) {
    let first = m.args.first().cloned().unwrap_or_default();
    match first.as_str() {
        "--background" => {}
        // Setup sends `--quit --unless-busy`: a recording or unsaved work
        // keeps us running, and setup is told so (instance::signal_busy).
        "--quit" => {
            if m.args.iter().any(|a| a == "--unless-busy") && busy() {
                metrics::note("quit_refused", "recording or unsaved work");
                instance::signal_busy();
            } else {
                unsafe { PostQuitMessage(0) }
            }
        }
        "--setup-done" => crate::editor::open_handler(
            crate::ui::handler::Context::Setup {
                updated: m.args.iter().any(|a| a == "--updated"),
            },
            false,
        ),
        // Hidden: the Win+Shift+S window in another context (renders).
        "--handler-window" => crate::editor::open_handler(
            match m.args.get(1).map(String::as_str) {
                Some("lost") => crate::ui::handler::Context::Lost,
                Some("setup") => crate::ui::handler::Context::Setup { updated: false },
                _ => crate::ui::handler::Context::FirstRun,
            },
            false,
        ),
        "--settings" => crate::editor::open_settings(),
        // From the main window: --snip <mode> <delay> / --record
        "--snip" => {
            let mode = mode_from_name(m.args.get(1).map(String::as_str).unwrap_or(""));
            let delay = m.args.get(2).and_then(|d| d.parse().ok()).unwrap_or(0);
            let req = overlay::Request {
                mode,
                enabled: ModeSet::ALL,
                kind: Kind::Snip,
                allow_kind_switch: true,
                text_extractor: false,
            };
            start_capture(req, delay, m.t0);
        }
        "--text" => {
            let req = overlay::Request {
                mode: Mode::Rectangle,
                enabled: ModeSet::ALL,
                kind: Kind::Snip,
                allow_kind_switch: false,
                text_extractor: true,
            };
            start_capture(req, 0, m.t0);
        }
        "--record" => {
            let req = overlay::Request {
                mode: Mode::RectangleRecord,
                enabled: ModeSet::ALL,
                kind: Kind::Record,
                allow_kind_switch: true,
                text_extractor: false,
            };
            start_capture(req, 0, m.t0);
        }
        "" => crate::editor::open_home(),
        a if a.to_ascii_lowercase().starts_with("ms-screenclip:")
            || a.to_ascii_lowercase().starts_with("ms-screensketch:") =>
        {
            handle_uri(a, m.t0)
        }
        a => {
            let p = PathBuf::from(a);
            let p = if p.is_relative() {
                PathBuf::from(&m.cwd).join(p)
            } else {
                p
            };
            if p.is_file() {
                crate::editor::open_file(&p);
            } else {
                crate::editor::open_home();
            }
        }
    }
}

/// A recording (or its countdown) or unsaved work is open: quitting now
/// would lose it. `GRAVESNIP_TEST_BUSY` makes a test instance say so.
fn busy() -> bool {
    (std::env::var_os("GRAVESNIP_INSTANCE").is_some()
        && std::env::var_os("GRAVESNIP_TEST_BUSY").is_some())
        || crate::recorder::is_active()
        || crate::ui::any_unsaved()
}

/// The lost-default watch runs in the user's resident, and in a test
/// instance only when the default is injected (GRAVESNIP_TEST_HANDLER).
fn handler_watch_on() -> bool {
    let instance = std::env::var_os("GRAVESNIP_INSTANCE").is_some();
    let quiet = std::env::var_os("GRAVESNIP_TEST_QUIET").is_some();
    if instance {
        std::env::var_os("GRAVESNIP_TEST_HANDLER").is_some()
    } else {
        !quiet
    }
}

fn start_handler_watch(hwnd: HWND) {
    if !handler_watch_on() {
        return;
    }
    let s = settings();
    *WATCH.lock().unwrap() = Some(gravesnip_core::handler::Watch::new(
        s.handler_was_default,
        s.handler_never_ask,
    ));
    // The first look waits until sign-in (or setup) has settled.
    let first = std::env::var("GRAVESNIP_TEST_HANDLER_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER_HANDLER, first, None);
        let _ = SetTimer(Some(hwnd), TIMER_HANDLER_HOURLY, 60 * 60 * 1000, None);
        let entry = SHChangeNotifyEntry {
            pidl: std::ptr::null_mut(),
            fRecursive: true.into(),
        };
        SHChangeNotifyRegister(
            hwnd,
            SHCNRF_ShellLevel,
            SHCNE_ASSOCCHANGED.0 as i32,
            WM_APP_ASSOC,
            1,
            &entry,
        );
    }
}

/// The user just made gravesnip the default (the Win+Shift+S window or
/// Settings). The loss watch starts from "ours" at once, so a loss right
/// after is noticed, and an earlier "Don't ask again" no longer applies:
/// it was about a default the user has now chosen again.
pub fn handler_became_default() {
    if let Some(w) = WATCH.lock().unwrap().as_mut() {
        w.observe(true);
        w.never_ask = false;
    }
    update_settings(|s| {
        s.handler_prompt_done = true;
        s.handler_was_default = true;
        s.handler_never_ask = false;
    });
}

/// One look at the ms-screenclip default, fed to the watch.
fn handler_look(hwnd: HWND) {
    use gravesnip_core::handler::Step;
    let ours = registration::is_default_handler();
    let never = settings().handler_never_ask;
    let (step, was) = {
        let mut g = WATCH.lock().unwrap();
        let Some(w) = g.as_mut() else { return };
        w.never_ask = never;
        (w.observe(ours), w.was_default)
    };
    if settings().handler_was_default != was {
        update_settings(|s| s.handler_was_default = was);
    }
    metrics::note("handler_look", &format!("ours={ours} step={step:?}"));
    match step {
        Step::Nothing => {}
        Step::LookAgain => unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_HANDLER, 5_000, None);
        },
        Step::Prompt => {
            if crate::headless::active() {
                metrics::event("handler_lost_prompt", &[("suppressed", 1.0)]);
            } else if !crate::ui::handler::is_open() {
                metrics::event("handler_lost_prompt", &[("suppressed", 0.0)]);
                if toast::show_handler_lost(hwnd).is_err() {
                    crate::editor::open_handler(crate::ui::handler::Context::Lost, false);
                }
            }
        }
    }
}

fn respond(
    redirect: &Option<String>,
    status: Status,
    corr: &str,
    token: Option<&str>,
    discover: Option<&str>,
) {
    if let Some(r) = callback_target(redirect) {
        let u = uri::response_uri(r, status, corr, token, discover);
        registration::shell_open(&u);
    }
}

/// The redirect URI a response may be opened at. One that fails
/// validation gets no answer at all, not even the 400: opening it would let
/// a link make gravesnip launch a web, file, UNC or ms-screenclip address.
fn callback_target(redirect: &Option<String>) -> Option<&str> {
    redirect
        .as_deref()
        .filter(|r| uri::redirect_uri_is_valid(r))
}

fn new_correlation() -> String {
    windows::core::GUID::new()
        .map(|g| format!("{g:?}").to_ascii_lowercase())
        .unwrap_or_else(|_| "00000000-0000-0000-0000-000000000000".into())
}

fn handle_uri(u: &str, t0: u64) {
    match uri::parse(u) {
        Err(e) => {
            let corr = e.correlation_id.unwrap_or_else(new_correlation);
            respond(&e.redirect_uri, Status::BadRequest, &corr, None, None);
        }
        Ok(Request::Discover { common }) => {
            let corr = common.correlation_id.unwrap_or_else(new_correlation);
            respond(
                &common.redirect_uri,
                Status::Success,
                &corr,
                None,
                Some(&uri::discover_json()),
            );
        }
        Ok(Request::Edit { file, .. }) => match file {
            Some(f) => crate::editor::open_file(std::path::Path::new(&f)),
            None => crate::editor::open_home(),
        },
        Ok(Request::Capture {
            video,
            mode,
            enabled,
            common,
            ..
        }) => {
            // A newer request replaces an unanswered one; tell the old
            // caller it was cancelled so it is not left waiting.
            let prev = with_app(|a| a.api.take()).flatten();
            if let Some(p) = prev {
                respond(&p.redirect, Status::Cancelled, &p.correlation, None, None);
            }
            let corr = common
                .correlation_id
                .clone()
                .unwrap_or_else(new_correlation);
            with_app(|a| {
                a.api = Some(ApiCall {
                    redirect: common.redirect_uri.clone(),
                    correlation: corr,
                    video,
                })
            });
            let req = overlay::Request {
                mode,
                enabled,
                kind: if video { Kind::Record } else { Kind::Snip },
                allow_kind_switch: enabled.contains(Mode::RectangleRecord)
                    && enabled.union(ModeSet::RECORD_ALL) != ModeSet::RECORD_ALL,
                text_extractor: false,
            };
            start_capture(req, 0, t0);
        }
        Ok(Request::Shell {
            mode,
            delay_seconds,
            ..
        }) => {
            let last = settings().last_mode.clone();
            let mode = mode.unwrap_or(match last.as_deref() {
                Some("window") => Mode::Window,
                Some("freeform") => Mode::Freeform,
                _ => Mode::Rectangle,
            });
            let req = overlay::Request {
                mode,
                enabled: ModeSet::ALL,
                kind: Kind::Snip,
                allow_kind_switch: true,
                text_extractor: false,
            };
            start_capture(req, delay_seconds.unwrap_or(0), t0);
        }
    }
}

pub fn start_capture(req: overlay::Request, delay: u32, t0: u64) {
    if overlay::is_open() {
        // Bug fix 1: a trigger while the overlay is up restarts the
        // selection on the same overlay. No new window, no new process.
        overlay::restart(req);
        metrics::event("overlay_restart", &[]);
        return;
    }
    if delay > 0 {
        with_app(|a| {
            a.pending = Some((req, t0));
            unsafe {
                let _ = SetTimer(Some(a.hwnd), TIMER_DELAY, delay * 1000, None);
            }
        });
        return;
    }
    let got = with_app(|a| {
        let ms = capture::monitors();
        let t = std::time::Instant::now();
        let frames = match a.capturer.as_mut() {
            Some(c) => c.capture_all(&ms, None),
            None => ms
                .iter()
                .map(|m| {
                    capture::gdi(&m.rect).unwrap_or_else(|_| Frame {
                        width: 1,
                        height: 1,
                        stride: 4,
                        bgra: vec![0, 0, 0, 255],
                    })
                })
                .collect(),
        };
        let backend = a
            .capturer
            .as_ref()
            .map(|c| format!("{:?}", c.last_backend))
            .unwrap_or("Gdi".into());
        (
            a.hwnd,
            ms,
            frames,
            t.elapsed().as_secs_f64() * 1000.0,
            backend,
        )
    });
    let Some((hwnd, ms, frames, cap_ms, backend)) = got else {
        return;
    };
    overlay::open(hwnd, ms, frames, req);
    OVERLAY_OPEN.store(true, Ordering::SeqCst);
    unsafe {
        let _ = DwmFlush();
    }
    let since_launch = if t0 != 0 {
        metrics::qpc_ms_since(t0)
    } else {
        -1.0
    };
    metrics::event(
        "overlay_shown",
        &[
            ("capture_ms", cap_ms),
            ("launch_to_visible_ms", since_launch),
        ],
    );
    metrics::note("capture_backend", &backend);
}

fn on_overlay_done() {
    OVERLAY_OPEN.store(false, Ordering::SeqCst);
    let Some(o) = overlay::take_outcome() else {
        return;
    };
    let api = with_app(|a| a.api.take()).flatten();
    match o {
        Outcome::Cancelled => {
            if let Some(c) = api {
                respond(&c.redirect, Status::Cancelled, &c.correlation, None, None);
            }
        }
        // Monitors changed under the overlay. An API caller gets Cancelled
        // (it can ask again); a hotkey or home-window snip opens again on a
        // fresh capture once the display has had a moment to settle.
        Outcome::DisplayChanged { req } => {
            metrics::event("overlay_display_changed", &[]);
            if let Some(c) = api {
                respond(&c.redirect, Status::Cancelled, &c.correlation, None, None);
            } else {
                with_app(|a| {
                    a.pending = Some((req, 0));
                    unsafe {
                        let _ = SetTimer(Some(a.hwnd), TIMER_DELAY, 500, None);
                    }
                });
            }
        }
        Outcome::Image {
            frame,
            mode,
            t_release,
            mut post,
            rect,
        } => {
            let hwnd = with_app(|a| a.hwnd).unwrap();
            // Bug fix 2: clipboard first, before anything else runs.
            // GRAVESNIP_TEST_QUIET: hidden-desktop tests leave the user's
            // clipboard (shared by the window station), screenshots folder
            // and notifications alone.
            let quiet = std::env::var_os("GRAVESNIP_TEST_QUIET").is_some();
            // "Save to" from quick markup asks for a file instead.
            let copied = quiet
                || matches!(post, Post::SaveTo | Post::Share)
                || clipboard::put_image(hwnd, frame.clone());
            let clip_ms = t_release.elapsed().as_secs_f64() * 1000.0;
            // In quiet test runs nothing was copied: no number to report,
            // only the moment the clipboard would have been set, which
            // hidden-desktop tests compare with the time they posted the
            // mouse-up (tests/bugs/hidden-bugs.ps1).
            if quiet {
                metrics::event(
                    "test_clipboard_point",
                    &[
                        ("qpc_ms", metrics::qpc_ms_since(0)),
                        ("w", frame.width as f64),
                        ("h", frame.height as f64),
                    ],
                );
            } else {
                metrics::event(
                    "clipboard_set",
                    &[
                        ("mouseup_to_clipboard_ms", clip_ms),
                        ("ok", copied as i32 as f64),
                        ("w", frame.width as f64),
                        ("h", frame.height as f64),
                    ],
                );
            }
            let mode_name = match mode {
                Mode::Window => "window",
                Mode::Freeform => "freeform",
                _ => "rectangle",
            };
            // Quiet test runs share the user's settings file: leave it.
            if !quiet {
                update_settings(|s| s.last_mode = Some(mode_name.into()));
            }
            let st = settings();
            let id = with_app(|a| {
                a.captures.push(PathBuf::new());
                a.captures.len() - 1
            })
            .unwrap();
            let (auto_save, dir) = (st.auto_save_screenshots, screenshots_dir(&st));
            let api_corr = api.map(|c| (c.redirect, c.correlation));
            let h = hwnd.0 as isize;
            if post == Post::SaveTo
                && (!quiet || std::env::var_os("GRAVESNIP_TEST_SAVE_TO").is_some())
            {
                let (f, d, name) = (
                    frame.clone(),
                    dir.clone(),
                    timestamp_name("Screenshot", "png"),
                );
                std::thread::spawn(move || overlay::save::save_as(&f, &d, &name));
            }
            let share_on = !quiet || std::env::var_os("GRAVESNIP_TEST_SHARE").is_some();
            // No share sheet: do not lose the snip, take the normal path.
            if post == Post::Share
                && share_on
                && overlay::share::share(&frame, rect, &timestamp_name("Screenshot", "png"))
                    .is_err()
            {
                if !quiet {
                    clipboard::put_image(hwnd, frame.clone());
                }
                post = Post::Normal;
            }
            // "Copy only", "Save to" and "Share" skip auto-save and the notification;
            // a launch-API caller still gets its answer.
            let auto_save = auto_save && post == Post::Normal;
            if !quiet && (post == Post::Normal || api_corr.is_some()) {
                std::thread::spawn(move || {
                    after_capture(HWND(h as _), id, frame, auto_save, dir, api_corr)
                });
            }
        }
        Outcome::RecordRegion {
            rect,
            monitor,
            mic,
            system,
            mic_device,
        } => {
            // Hidden-desktop tests stop here: recording would capture the
            // user's real screen.
            if std::env::var_os("GRAVESNIP_TEST_QUIET").is_some() {
                metrics::record(
                    "test_record_region",
                    serde_json::json!({
                        "x": rect.left,
                        "y": rect.top,
                        "w": rect.width(),
                        "h": rect.height(),
                        "mic": mic as i32,
                        "system": system as i32,
                        "mic_device": mic_device,
                    }),
                );
                return;
            }
            crate::recorder::start(
                rect,
                monitor,
                api.map(|c| (c.redirect, c.correlation)),
                Some(crate::recorder::AudioChoice {
                    mic,
                    system,
                    mic_device,
                }),
            );
        }
    }
}

/// Everything that is not on the clipboard path: save, toast, API reply.
/// Called on the resident thread when a recording ends: toast with a
/// click-to-open, and the answer for a launch-API caller.
pub fn recording_finished(path: Option<&std::path::Path>, api: Option<(Option<String>, String)>) {
    let hwnd = resident_hwnd();
    if let Some(p) = path {
        let id = with_app(|a| {
            a.captures.push(p.to_path_buf());
            a.captures.len() - 1
        })
        .unwrap_or(0);
        // Hidden-desktop tests leave the user's notifications alone.
        if std::env::var_os("GRAVESNIP_TEST_QUIET").is_none() {
            let _ = toast::show_recording(hwnd, id, p);
        }
        // Like the original, the player opens once a recording stops;
        // recordings made for another app go back to it instead. Only in
        // the resident (`--test-record` runs the recorder on its own).
        if api.is_none() && !hwnd.is_invalid() {
            crate::editor::open_video(p);
        }
    }
    if let Some((redirect, corr)) = api {
        match path.and_then(|p| crate::sharing::file_token(p).ok()) {
            Some(t) => respond(&redirect, Status::Success, &corr, Some(&t), None),
            None if path.is_none() => respond(&redirect, Status::Cancelled, &corr, None, None),
            None => respond(&redirect, Status::Internal, &corr, None, None),
        }
    }
}

fn after_capture(
    hwnd: HWND,
    id: usize,
    frame: Frame,
    auto_save: bool,
    dir: PathBuf,
    api: Option<(Option<String>, String)>,
) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }
    let path = if auto_save {
        let _ = std::fs::create_dir_all(&dir);
        let p = unique(&dir, &timestamp_name("Screenshot", "png"));
        crate::imaging::save(&frame, &p).ok().map(|_| p)
    } else {
        None
    };
    let thumb = path.clone().or_else(|| {
        let d = data_dir().join("temp");
        let _ = std::fs::create_dir_all(&d);
        let p = d.join(format!("capture-{id}.png"));
        crate::imaging::save(&frame, &p).ok().map(|_| p)
    });
    if let Some(t) = &thumb {
        let t2 = t.clone();
        unsafe {
            let b = Box::new((id, t2));
            let _ = PostMessageW(
                Some(hwnd),
                WM_APP + 30,
                WPARAM(0),
                LPARAM(Box::into_raw(b) as isize),
            );
        }
        let _ = toast::show_capture(hwnd, id, t, path.is_some(), false);
    }
    if let Some((redirect, corr)) = api {
        let token = thumb
            .as_ref()
            .and_then(|p| crate::sharing::file_token(p).ok());
        match token {
            Some(t) => respond(&redirect, Status::Success, &corr, Some(&t), None),
            None => respond(&redirect, Status::Internal, &corr, None, None),
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APP_FORWARD => {
            loop {
                let m = QUEUE.lock().unwrap().pop_front();
                match m {
                    Some(m) => dispatch(m),
                    None => break,
                }
            }
            LRESULT(0)
        }
        WM_APP_OVERLAY_DONE => {
            on_overlay_done();
            LRESULT(0)
        }
        WM_APP_TOAST_CLICK => {
            let p = with_app(|a| a.captures.get(wp.0).cloned()).flatten();
            if let Some(p) = p.filter(|p| p.exists()) {
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) {
                    crate::editor::open_video(&p);
                } else {
                    crate::editor::open_file(&p);
                }
            }
            LRESULT(0)
        }
        m if m == WM_APP + 30 => {
            let b = Box::from_raw(lp.0 as *mut (usize, PathBuf));
            with_app(|a| {
                if let Some(slot) = a.captures.get_mut(b.0) {
                    *slot = b.1.clone();
                }
            });
            LRESULT(0)
        }
        WM_APP_ASSOC => {
            // Several arrive per change; look once things are quiet.
            let _ = SetTimer(Some(hwnd), TIMER_HANDLER, 3_000, None);
            LRESULT(0)
        }
        WM_APP_HANDLER_TOAST => {
            match wp.0 {
                1 => crate::editor::open_handler(crate::ui::handler::Context::Lost, true),
                2 => update_settings(|s| s.handler_never_ask = true),
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wp.0 == TIMER_HANDLER {
                let _ = KillTimer(Some(hwnd), TIMER_HANDLER);
                handler_look(hwnd);
            } else if wp.0 == TIMER_HANDLER_HOURLY {
                handler_look(hwnd);
            } else if wp.0 == TIMER_HEARTBEAT {
                HEARTBEAT.store(metrics::now_ms(), Ordering::Relaxed);
            } else if wp.0 == TIMER_DELAY {
                let _ = KillTimer(Some(hwnd), TIMER_DELAY);
                if let Some((req, t0)) = with_app(|a| a.pending.take()).flatten() {
                    start_capture(req, 0, t0);
                }
            }
            LRESULT(0)
        }
        WM_RENDERFORMAT => {
            clipboard::render(wp.0 as u32);
            LRESULT(0)
        }
        WM_RENDERALLFORMATS => {
            clipboard::render_all(hwnd);
            LRESULT(0)
        }
        clipboard::WM_APP_CLIP_FILL => {
            clipboard::fill(hwnd, wp.0 as u64);
            LRESULT(0)
        }
        WM_DESTROYCLIPBOARD => {
            clipboard::release();
            LRESULT(0)
        }
        WM_APP_SETTINGS => {
            crate::editor::theme_changed();
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            crate::editor::theme_changed();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

static SETTINGS: std::sync::Mutex<Option<(Settings, PathBuf)>> = std::sync::Mutex::new(None);

/// A copy of the current settings. Safe from any thread.
/// For the command-line tools that run without the resident: loads the
/// data folder's settings so `settings()` and `update_settings` see them.
pub fn load_settings_once() {
    let mut g = SETTINGS.lock().unwrap();
    if g.is_none() {
        let path = data_dir().join("settings.json");
        *g = Some((Settings::load(&path), path));
    }
}

pub fn settings() -> Settings {
    SETTINGS
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.0.clone())
        .unwrap_or_default()
}

/// Changes, saves and applies settings. Safe from any thread; side effects
/// that need the main thread are posted to the resident window.
pub fn update_settings(f: impl FnOnce(&mut Settings)) {
    let (start, changed) = {
        let mut g = SETTINGS.lock().unwrap();
        let Some((s, path)) = g.as_mut() else { return };
        let before = s.clone();
        f(s);
        if *s == before {
            return;
        }
        let _ = s.save(path);
        apply_theme(s);
        (
            s.start_at_login,
            s.start_at_login != before.start_at_login || s.theme != before.theme,
        )
    };
    if changed {
        registration::set_start_at_login(start);
        unsafe {
            let _ = PostMessageW(Some(resident_hwnd()), WM_APP_SETTINGS, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn resident_hwnd() -> HWND {
    HWND(RESIDENT.load(Ordering::SeqCst) as _)
}

#[allow(dead_code)]
fn _h(_: HSTRING) {}

#[cfg(test)]
mod callback_tests {
    use super::callback_target;

    #[test]
    fn rejected_redirect_uris_are_never_opened() {
        for bad in [
            "https://example.com/x",
            "http://example.com",
            "file:///C:/Windows/System32/calc.exe",
            "\\\\server\\share\\x",
            "ms-screenclip:edit",
            "my-app://r#frag",
            " my-app://r",
        ] {
            assert_eq!(callback_target(&Some(bad.into())), None, "{bad}");
        }
        assert_eq!(
            callback_target(&Some("my-app://response".into())),
            Some("my-app://response")
        );
        assert_eq!(callback_target(&None), None);
    }
}
