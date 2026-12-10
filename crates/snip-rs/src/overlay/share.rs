//! "Share" from the quick markup bar: the Windows share sheet with the
//! marked-up snip as a bitmap (backed by a PNG in a temp folder). Sharing
//! it as a file too would need an IIterable<IStorageItem>, which the
//! crate's enabled features cannot build; see docs/decisions/overlay.md.
//!
//! The share sheet needs a window to anchor to. The overlay is gone by
//! then, so a 1 px invisible tool window is made at the selection; it stays
//! until the next share (the sheet calls back into it while open).

use crate::capture::Frame;
use snip_core::geometry::Rect;
use std::cell::RefCell;
use windows::core::{w, HSTRING};
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::TypedEventHandler;
use windows::Storage::StorageFile;
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

struct Anchor {
    hwnd: HWND,
    dtm: DataTransferManager,
    token: i64,
}

thread_local! {
    static ANCHOR: RefCell<Option<Anchor>> = const { RefCell::new(None) };
}

fn drop_anchor() {
    if let Some(a) = ANCHOR.with(|x| x.borrow_mut().take()) {
        unsafe {
            let _ = a.dtm.RemoveDataRequested(a.token);
            let _ = DestroyWindow(a.hwnd);
        }
    }
}

/// Writes `frame` to a fresh temp folder and opens the share sheet for it,
/// anchored at `rect` (virtual px). Must run on a thread with a message
/// loop (the resident thread).
pub fn share(frame: &Frame, rect: Rect, name: &str) -> windows::core::Result<()> {
    drop_anchor();
    // One folder per share; older ones go when a new share starts.
    let root = crate::app::local_app_data().join("snip-rs").join("share");
    let _ = std::fs::remove_dir_all(&root);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = root.join(stamp.to_string());
    std::fs::create_dir_all(&dir).map_err(|_| windows::core::Error::from(E_FAIL))?;
    let path = dir.join(name);
    crate::imaging::save(frame, &path)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    let bitmap = RandomAccessStreamReference::CreateFromFile(&file)?;
    let title = HSTRING::from(name);
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: inst.into(),
            lpszClassName: w!("snip-rs.share"),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) / 2;
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TOPMOST,
            w!("snip-rs.share"),
            w!("Share"),
            WS_POPUP,
            cx,
            cy,
            1,
            1,
            None,
            None,
            Some(inst.into()),
            None,
        )?;
        let _ = windows::Win32::UI::WindowsAndMessaging::SetLayeredWindowAttributes(
            hwnd,
            COLORREF(0),
            0,
            LWA_ALPHA,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        let _ = SetForegroundWindow(hwnd);
        let interop: IDataTransferManagerInterop =
            windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let dtm: DataTransferManager = interop.GetForWindow(hwnd)?;
        let token = dtm.DataRequested(&TypedEventHandler::<
            DataTransferManager,
            DataRequestedEventArgs,
        >::new(move |_, args| {
            if let Some(a) = args.as_ref() {
                let data = a.Request()?.Data()?;
                data.Properties()?.SetTitle(&title)?;
                data.SetBitmap(&bitmap)?;
            }
            Ok(())
        }))?;
        ANCHOR.with(|x| *x.borrow_mut() = Some(Anchor { hwnd, dtm, token }));
        // Test hook: the sheet is shell UI that may show on the interactive
        // desktop, so tests stop here and record the file instead.
        if let Some(rec) = std::env::var_os("SNIP_RS_TEST_SHARE") {
            let _ = std::fs::write(rec, path.to_string_lossy().as_bytes());
            return Ok(());
        }
        interop.ShowShareUIForWindow(hwnd)
    }
}
