//! XAML host. One STA thread owns every XAML island window (main window,
//! settings, dialogs). It is started lazily, the first time a window is
//! needed, so the capture path (resident thread, overlay, clipboard) never
//! waits for XAML and keeps working if XAML cannot start at all.
//!
//! System XAML (Windows.UI.Xaml) comes with Windows. The WinUI 2.8 controls
//! come from the Microsoft.UI.Xaml.2.8 framework package, which we add to
//! our process with the OS dynamic dependency API. We never touch the
//! package itself.
// The hand-declared COM interfaces below keep their C++ method names.
#![allow(non_snake_case)]

pub mod canvas;
pub mod editor;
mod editor_cmds;
mod editor_xaml;
pub mod handler;
pub mod home;
pub mod markup;
pub mod player;
pub mod player_media;
mod player_xaml;
pub mod settings;

use gravesnip_xaml as x;
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use std::sync::mpsc;
use windows::core::{w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{implement, interface, IUnknown, GUID, HRESULT, HSTRING};

const WM_UI_RUN: u32 = WM_APP + 1;

/// 0 = not started, 1 = starting, 2 = ready, 3 = failed
static STATE: AtomicU8 = AtomicU8::new(0);
static MSG_HWND: AtomicIsize = AtomicIsize::new(0);
static TX: std::sync::Mutex<Option<mpsc::Sender<Job>>> = std::sync::Mutex::new(None);

type Job = Box<dyn FnOnce() + Send>;

/// Runs `f` on the XAML thread, starting it if needed.
pub fn run(f: impl FnOnce() + Send + 'static) {
    if STATE.load(Ordering::SeqCst) == 0 {
        start();
    }
    let tx = TX.lock().unwrap().clone();
    if let Some(tx) = tx {
        if tx.send(Box::new(f)).is_ok() {
            let h = MSG_HWND.load(Ordering::SeqCst);
            if h != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as _)), WM_UI_RUN, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

/// Whether XAML failed to start (missing framework package, old Windows).
pub fn failed() -> bool {
    STATE.load(Ordering::SeqCst) == 3
}

/// Whether the XAML thread is up (it is only started on demand).
pub fn ready() -> bool {
    STATE.load(Ordering::SeqCst) == 2
}

/// Any window with unsaved work. Safe from any thread except the XAML
/// thread; waits up to 1 s for it and counts a timeout as unsaved (better
/// to keep the app running than to lose an edit).
pub fn any_unsaved() -> bool {
    if !ready() {
        return false;
    }
    let (tx, rx) = mpsc::channel();
    run(move || {
        let _ = tx.send(editor::any_unsaved());
    });
    rx.recv_timeout(std::time::Duration::from_secs(1))
        .unwrap_or(true)
}

/// Starts the XAML thread ahead of time so the first window opens fast.
pub fn prewarm() {
    if STATE.load(Ordering::SeqCst) == 0 {
        start();
    }
}

fn start() {
    if STATE
        .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let (tx, rx) = mpsc::channel::<Job>();
    *TX.lock().unwrap() = Some(tx);
    let (ready_tx, ready_rx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("snip-ui".into())
        .spawn(move || thread_main(rx, ready_tx))
        .expect("spawn ui thread");
    // Wait until the message window exists so posts are not lost; XAML init
    // itself happens after this on the UI thread.
    let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(5));
}

thread_local! {
    static WINDOWS: RefCell<Vec<Host>> = const { RefCell::new(Vec::new()) };
    static CORE: RefCell<Option<Core>> = const { RefCell::new(None) };
}

struct Core {
    _app: x::Application,
    _manager: x::WindowsXamlManager,
}

/// One top level window with a XAML island filling its client area.
pub struct Host {
    pub hwnd: HWND,
    island: HWND,
    source: x::DesktopWindowXamlSource,
    native2: IDesktopWindowXamlSourceNative2,
    pub min: (i32, i32),
    on_close: Option<Box<dyn FnMut() -> bool>>,
}

fn thread_main(rx: mpsc::Receiver<Job>, ready: mpsc::Sender<()>) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(msg_proc),
            hInstance: hinst.into(),
            lpszClassName: w!("gravesnip.ui.msg"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(Some(hinst.into()), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: w!("gravesnip.window"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let h = CreateWindowExW(
            Default::default(),
            w!("gravesnip.ui.msg"),
            w!(""),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst.into()),
            None,
        )
        .unwrap_or_default();
        MSG_HWND.store(h.0 as isize, Ordering::SeqCst);
    }
    let _ = ready.send(());

    let t0 = std::time::Instant::now();
    match init_xaml() {
        Ok(core) => {
            CORE.with(|c| *c.borrow_mut() = Some(core));
            STATE.store(2, Ordering::SeqCst);
            crate::metrics::event("xaml_ready", &[("ms", t0.elapsed().as_secs_f64() * 1000.0)]);
        }
        Err(e) => {
            STATE.store(3, Ordering::SeqCst);
            crate::metrics::note("xaml_failed", &format!("{e:?}"));
        }
    }

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_UI_RUN {
                while let Ok(job) = rx.try_recv() {
                    job();
                }
                continue;
            }
            let handled =
                WINDOWS.with(|w| w.borrow().iter().any(|h| pre_translate(&h.native2, &msg)));
            if !handled {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

// ---------- XAML application (COM aggregation), WinUI metadata ----------

#[implement(x::IXamlMetadataProvider, Compose = true)]
struct XApp {
    provider: x::XamlControlsXamlMetaDataProvider,
}

impl x::IXamlMetadataProvider_Impl for XApp_Impl {
    fn GetXamlType(&self, t: &x::TypeName) -> windows_core::Result<x::IXamlType> {
        self.provider.GetXamlType(t)
    }
    fn GetXamlTypeByFullName(&self, name: &HSTRING) -> windows_core::Result<x::IXamlType> {
        self.provider.GetXamlTypeByFullName(&name.to_string_lossy())
    }
    fn GetXmlnsDefinitions(&self) -> windows_core::Result<windows_core::Array<x::XmlnsDefinition>> {
        self.provider.GetXmlnsDefinitions()
    }
}

// Native interop interfaces of DesktopWindowXamlSource (windows.ui.xaml.hosting.desktopwindowxamlsource.h).
#[interface("3cbcf1bf-2f76-4e9c-96ab-e84b37972554")]
unsafe trait IDesktopWindowXamlSourceNative: IUnknown {
    fn AttachToWindow(&self, parent: HWND) -> HRESULT;
    fn get_WindowHandle(&self, hwnd: *mut HWND) -> HRESULT;
}

#[interface("e3dcd8c7-3057-4692-99c3-7b7720afda31")]
unsafe trait IDesktopWindowXamlSourceNative2: IDesktopWindowXamlSourceNative {
    fn PreTranslateMessage(&self, msg: *const MSG, result: *mut windows_core::BOOL) -> HRESULT;
}

fn pre_translate(n: &IDesktopWindowXamlSourceNative2, msg: &MSG) -> bool {
    let mut r = windows_core::BOOL(0);
    unsafe { n.PreTranslateMessage(msg, &mut r).is_ok() && r.as_bool() }
}

// Documented on learn.microsoft.com but absent from the public metadata.
// Makes every island on the thread see-through so the Mica backdrop shows.
#[interface("06636c29-5a17-458d-8ea2-2422d997a922")]
unsafe trait IXamlSourceTransparency: IUnknown {
    fn GetIids(&self, count: *mut u32, iids: *mut *mut GUID) -> HRESULT;
    fn GetRuntimeClassName(&self, name: *mut *mut core::ffi::c_void) -> HRESULT;
    fn GetTrustLevel(&self, level: *mut i32) -> HRESULT;
    fn get_IsBackgroundTransparent(&self, value: *mut bool) -> HRESULT;
    fn put_IsBackgroundTransparent(&self, value: bool) -> HRESULT;
}

fn add_winui_dependency() -> windows_core::Result<()> {
    use windows::Win32::Storage::Packaging::Appx::*;
    unsafe {
        let id: PWSTR = TryCreatePackageDependency(
            windows::Win32::Security::PSID::default(),
            w!("Microsoft.UI.Xaml.2.8_8wekyb3d8bbwe"),
            PACKAGE_VERSION::default(),
            PackageDependencyProcessorArchitectures_Neutral
                | PackageDependencyProcessorArchitectures_X64,
            PackageDependencyLifetimeKind_Process,
            PCWSTR::null(),
            CreatePackageDependencyOptions_None,
        )?;
        let mut ctx = PACKAGEDEPENDENCY_CONTEXT::default();
        AddPackageDependency(
            PCWSTR(id.0),
            0,
            AddPackageDependencyOptions_None,
            &mut ctx,
            None,
        )?;
    }
    Ok(())
}

fn init_xaml() -> windows_core::Result<Core> {
    if std::env::var_os("GRAVESNIP_NO_XAML").is_some() {
        return Err(windows_core::Error::from_hresult(HRESULT(
            0x80070490u32 as i32,
        )));
    }
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    add_winui_dependency()?;
    // Order matters: Application subclass, then the manager, then
    // transparency, then the WinUI resources.
    let app = x::Application::compose(XApp {
        provider: x::XamlControlsXamlMetaDataProvider::new()?,
    })?;
    let manager = x::WindowsXamlManager::InitializeForCurrentThread()?;
    if let Ok(t) = x::Window::Current().and_then(|w| w.cast::<IXamlSourceTransparency>()) {
        unsafe {
            let _ = t.put_IsBackgroundTransparent(true);
        }
    }
    let xcr = x::XamlControlsResources::new()?;
    app.Resources()?
        .MergedDictionaries()?
        .Append(&xcr.cast::<x::ResourceDictionary>()?)?;
    Ok(Core {
        _app: app,
        _manager: manager,
    })
}

pub fn set_theme(e: &x::FrameworkElement, dark: bool) {
    if let Ok(f) = e.cast::<x::IFrameworkElement2>() {
        let _ = f.SetRequestedTheme(if dark {
            x::ElementTheme::Dark
        } else {
            x::ElementTheme::Light
        });
    }
}

// ---------- windows ----------

pub fn is_dark() -> bool {
    match crate::app::settings().theme {
        gravesnip_core::settings::Theme::Dark => true,
        gravesnip_core::settings::Theme::Light => false,
        gravesnip_core::settings::Theme::System => crate::theme::is_dark(),
    }
}

/// Creates a window with Mica and a XAML island showing `root`. Must be
/// called on the XAML thread.
pub fn create_window(
    title: &str,
    root: &x::UIElement,
    size: (i32, i32),
    min: (i32, i32),
) -> windows_core::Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let dpi = GetDpiForWindow(GetDesktopWindow()).max(96) as i32;
        let s = |v: i32| v * dpi / 96;
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            w!("gravesnip.window"),
            &HSTRING::from(title),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            s(size.0),
            s(size.1),
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        apply_frame(hwnd);
        let source = x::DesktopWindowXamlSource::new()?;
        let native: IDesktopWindowXamlSourceNative = source.cast()?;
        let native2: IDesktopWindowXamlSourceNative2 = source.cast()?;
        native.AttachToWindow(hwnd).ok()?;
        let mut island = HWND::default();
        native.get_WindowHandle(&mut island).ok()?;
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let _ = SetWindowPos(island, None, 0, 0, rc.right, rc.bottom, SWP_SHOWWINDOW);
        source.SetContent(root)?;
        WINDOWS.with(|w| {
            w.borrow_mut().push(Host {
                hwnd,
                island,
                source,
                native2,
                min,
                on_close: None,
            })
        });
        Ok(hwnd)
    }
}

/// Mica backdrop, dark/light caption, frame extended over the client area.
pub fn apply_frame(hwnd: HWND) {
    unsafe {
        let backdrop: i32 = 2; // DWMSBT_MAINWINDOW
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as _,
            4,
        );
        let dark: i32 = is_dark() as i32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as _,
            4,
        );
        let m = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
    }
}

/// Sets a handler called when the user closes the window. Return false to
/// keep it open.
pub fn on_close(hwnd: HWND, f: impl FnMut() -> bool + 'static) {
    WINDOWS.with(|w| {
        if let Some(h) = w.borrow_mut().iter_mut().find(|h| h.hwnd == hwnd) {
            h.on_close = Some(Box::new(f));
        }
    });
}

pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn msg_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_SIZE => {
                let island =
                    WINDOWS.with(|w| w.borrow().iter().find(|h| h.hwnd == hwnd).map(|h| h.island));
                if let Some(island) = island {
                    let (cw, ch) = ((lp.0 & 0xFFFF) as i32, ((lp.0 >> 16) & 0xFFFF) as i32);
                    let _ = SetWindowPos(island, None, 0, 0, cw, ch, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let min =
                    WINDOWS.with(|w| w.borrow().iter().find(|h| h.hwnd == hwnd).map(|h| h.min));
                if let Some((mw, mh)) = min {
                    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                    let info = &mut *(lp.0 as *mut MINMAXINFO);
                    info.ptMinTrackSize.x = mw * dpi / 96;
                    info.ptMinTrackSize.y = mh * dpi / 96;
                }
                LRESULT(0)
            }
            WM_SETFOCUS => {
                // Give keyboard focus to the island.
                let island =
                    WINDOWS.with(|w| w.borrow().iter().find(|h| h.hwnd == hwnd).map(|h| h.island));
                if let Some(i) = island {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(i));
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                // Take the handler out while it runs: it may open dialogs
                // that pump messages and re-enter this window procedure.
                let cb = WINDOWS.with(|w| {
                    w.borrow_mut()
                        .iter_mut()
                        .find(|h| h.hwnd == hwnd)
                        .and_then(|h| h.on_close.take())
                });
                let close = match cb {
                    Some(mut f) => {
                        let r = f();
                        WINDOWS.with(|w| {
                            if let Some(h) = w.borrow_mut().iter_mut().find(|h| h.hwnd == hwnd) {
                                h.on_close = Some(f);
                            }
                        });
                        r
                    }
                    None => true,
                };
                if close {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                let host = WINDOWS.with(|w| {
                    let mut v = w.borrow_mut();
                    v.iter().position(|h| h.hwnd == hwnd).map(|i| v.remove(i))
                });
                if let Some(h) = host {
                    if let Ok(c) = h.source.cast::<x::IClosable>() {
                        let _ = c.Close();
                    }
                }
                LRESULT(0)
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                apply_frame(hwnd);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Re-applies the theme to every window, after a settings or system change.
pub fn theme_changed() {
    run(|| {
        let dark = is_dark();
        WINDOWS.with(|w| {
            for h in w.borrow().iter() {
                apply_frame(h.hwnd);
                if let Ok(c) = h
                    .source
                    .Content()
                    .and_then(|c| c.cast::<x::FrameworkElement>())
                {
                    set_theme(&c, dark);
                }
            }
        });
    });
}
