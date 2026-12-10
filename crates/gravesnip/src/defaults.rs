//! One click to make Win+Shift+S open gravesnip, through Windows' own UI.
//!
//! Windows writes the choice itself; we never touch UserChoice. The call
//! is the one Settings makes when you select MS-SCREENCLIP on an app's
//! Default apps page: Windows' "Execute Unknown" COM server (OpenWith.exe,
//! CLSID in `HKLM\...\CurrentVersion\OpenWith\OpenWithLauncher`), interface
//! IOpenWithLauncher, `Launch(hwnd, "ms-screenclip:", 0x200c)`. It shows
//! "Select a default app for 'MS-SCREENCLIP' links" with a single
//! "Set default" button. The interface is not documented: the IID and the
//! method are the ones Chromium uses for file types, and the protocol
//! form (the trailing colon and the flags) is what Windows.UI.AppDefaults
//! passes for a protocol row (docs/decisions/setup.md, "One-click
//! default"). If the call fails, the fallback is the documented
//! `ms-settings:defaultapps?registeredAppUser=gravesnip` page, where the
//! same dialog is one more click away.
//!
//! Nothing here runs in tests: it shows Windows UI on the user's screen.
//! `open_picker` refuses in any test run (`headless`: a test variable, or a
//! process on a hidden desktop); only the argument building is unit tested.

use std::ffi::c_void;
use windows::core::{Interface, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;

pub const PROTOCOL: &str = "ms-screenclip";
/// IOpenWithLauncher (shell32, OpenWith.exe).
pub const IID_OPEN_WITH_LAUNCHER: GUID = GUID::from_u128(0x6a283fe2_ecfa_4599_91c4_e80957137b26);
/// "Execute Unknown", the value of OpenWithLauncher on Windows 10 and 11.
pub const CLSID_EXECUTE_UNKNOWN: GUID = GUID::from_u128(0xe44e9428_bdbc_4987_a099_40dc8fd255e7);
/// What Windows.UI.AppDefaults passes for a protocol (0x2004 for a file
/// extension).
pub const LAUNCH_FLAGS_PROTOCOL: i32 = 0x200c;
const LAUNCHER_KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OpenWith";
/// HRESULT_FROM_WIN32(ERROR_CANCELLED): the user closed the dialog.
const E_CANCELLED: HRESULT = HRESULT(0x800704C7_u32 as i32);

#[repr(C)]
struct LauncherVtbl {
    base: windows::core::IUnknown_Vtbl,
    launch: unsafe extern "system" fn(*mut c_void, HWND, PCWSTR, i32) -> HRESULT,
}

/// The path argument for a protocol: its name and a colon, as Settings
/// builds it.
pub fn launch_arg(protocol: &str) -> String {
    format!("{}:", protocol.trim_end_matches(':'))
}

/// `{e44e9428-bdbc-4987-a099-40dc8fd255e7}` (braces optional).
pub fn parse_clsid(s: &str) -> Option<GUID> {
    let s = s.trim().trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = s.split('-').collect();
    if parts.iter().map(|p| p.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
        return None;
    }
    let hex: String = parts.concat();
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

/// The launcher's CLSID from the registry, or the known one.
pub fn launcher_clsid() -> GUID {
    read_hklm(LAUNCHER_KEY, "OpenWithLauncher")
        .and_then(|s| parse_clsid(&s))
        .unwrap_or(CLSID_EXECUTE_UNKNOWN)
}

fn read_hklm(path: &str, name: &str) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 256];
        let mut n = (buf.len() * 2) as u32;
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut n),
        )
        .ok()
        .ok()?;
        Some(String::from_utf16_lossy(
            &buf[..(n as usize / 2).saturating_sub(1)],
        ))
    }
}

/// What came of `open_picker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Win+Shift+S opens gravesnip now.
    Set,
    /// The dialog closed and gravesnip is not the default (cancelled,
    /// another app picked, or Windows is still writing it).
    NotSet,
    /// The dialog could not be opened; the Default apps page was.
    Fallback,
    /// Test run: nothing was shown.
    Suppressed,
}

/// `Launch` returning sooner than this is taken as "the dialog is still
/// open" (no person picks an app that fast).
pub const QUICK_RETURN_MS: u64 = 1500;
/// How long to watch for the choice after a quick return.
pub const OPEN_DIALOG_WAIT_MS: u64 = 120_000;
/// How long Windows may take to write the choice once the dialog closed.
pub const SETTLE_MS: u64 = 3000;

/// How long to wait for the default after `Launch` returned. Whether
/// `Launch` waits for the dialog to close is not documented: if it
/// returned success faster than anyone could choose, the dialog is most
/// likely still open, so watch for as long as a person may take instead
/// of saying "not set yet" while they are still choosing.
pub fn settle_wait_ms(returned_ok: bool, elapsed_ms: u64) -> u64 {
    if returned_ok && elapsed_ms < QUICK_RETURN_MS {
        OPEN_DIALOG_WAIT_MS
    } else {
        SETTLE_MS
    }
}

/// Opens Windows' default-app dialog for ms-screenclip and waits for it.
/// Blocking (the dialog is modal to `parent`): call it off the UI thread.
pub fn open_picker(parent: HWND) -> Outcome {
    if crate::headless::refuse("default-app dialog") {
        return Outcome::Suppressed;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let t = std::time::Instant::now();
    let r = launch(parent);
    let elapsed = t.elapsed().as_millis() as u64;
    crate::metrics::note(
        "handler_picker_launch",
        &format!("{:?} after {elapsed} ms", r.as_ref().map_err(|e| e.code())),
    );
    let ok = match r {
        Ok(()) => true,
        Err(e) if e.code() == E_CANCELLED => false,
        Err(e) => {
            crate::metrics::note("handler_picker", &format!("launch failed: {e}"));
            crate::registration::open_default_apps_page();
            return Outcome::Fallback;
        }
    };
    if wait_for_default(settle_wait_ms(ok, elapsed)) {
        Outcome::Set
    } else {
        Outcome::NotSet
    }
}

/// Polls `is_default_handler` for up to `ms`.
pub fn wait_for_default(ms: u64) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        if crate::registration::is_default_handler() {
            return true;
        }
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

fn launch(parent: HWND) -> windows::core::Result<()> {
    let arg = HSTRING::from(launch_arg(PROTOCOL));
    unsafe {
        let unk: windows::core::IUnknown =
            CoCreateInstance(&launcher_clsid(), None, CLSCTX_LOCAL_SERVER)?;
        let mut p: *mut c_void = std::ptr::null_mut();
        unk.query(&IID_OPEN_WITH_LAUNCHER, &mut p).ok()?;
        if p.is_null() {
            return Err(windows::Win32::Foundation::E_NOINTERFACE.into());
        }
        // The dialog runs in OpenWith.exe: let it come to the front.
        let _ = CoAllowSetForegroundWindow(&unk, None);
        let vt = *(p as *const *const LauncherVtbl);
        let hr = ((*vt).launch)(p, parent, PCWSTR(arg.as_ptr()), LAUNCH_FLAGS_PROTOCOL);
        drop(windows::core::IUnknown::from_raw(p));
        hr.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_match_what_settings_passes() {
        assert_eq!(launch_arg("ms-screenclip"), "ms-screenclip:");
        assert_eq!(launch_arg("ms-screenclip:"), "ms-screenclip:");
        assert_eq!(launch_arg(PROTOCOL), "ms-screenclip:");
        assert_eq!(LAUNCH_FLAGS_PROTOCOL, 0x200c);
        assert_eq!(
            format!("{IID_OPEN_WITH_LAUNCHER:?}").to_ascii_lowercase(),
            "6a283fe2-ecfa-4599-91c4-e80957137b26"
        );
        // The interface method is the fourth vtable slot, after IUnknown.
        assert_eq!(std::mem::offset_of!(LauncherVtbl, launch), 3 * 8);
    }

    #[test]
    fn a_quick_return_means_the_dialog_is_still_open() {
        // Returned at once: watch for as long as a person may take.
        assert_eq!(settle_wait_ms(true, 0), OPEN_DIALOG_WAIT_MS);
        assert_eq!(
            settle_wait_ms(true, QUICK_RETURN_MS - 1),
            OPEN_DIALOG_WAIT_MS
        );
        // Returned after a person could have chosen: a short settle.
        assert_eq!(settle_wait_ms(true, QUICK_RETURN_MS), SETTLE_MS);
        assert_eq!(settle_wait_ms(true, 20_000), SETTLE_MS);
        // Cancelled: the dialog is closed, whatever the time.
        assert_eq!(settle_wait_ms(false, 10), SETTLE_MS);
    }

    #[test]
    fn the_picker_never_opens_in_a_test_run() {
        // Only where the guard holds (a hidden desktop or a test variable;
        // tests/harness/run-hidden.ps1): elsewhere this would open
        // Windows' dialog on the screen.
        if !crate::headless::active() {
            return;
        }
        assert_eq!(open_picker(HWND::default()), Outcome::Suppressed);
    }

    #[test]
    fn clsid_parsing() {
        assert_eq!(
            parse_clsid("{e44e9428-bdbc-4987-a099-40dc8fd255e7}"),
            Some(CLSID_EXECUTE_UNKNOWN)
        );
        assert_eq!(
            parse_clsid("E44E9428-BDBC-4987-A099-40DC8FD255E7"),
            Some(CLSID_EXECUTE_UNKNOWN)
        );
        assert_eq!(parse_clsid("{e44e9428-bdbc-4987-a099}"), None);
        assert_eq!(parse_clsid("{g44e9428-bdbc-4987-a099-40dc8fd255e7}"), None);
        assert_eq!(parse_clsid(""), None);
    }

    #[test]
    fn launcher_clsid_is_read_from_the_registry_or_known() {
        // Read only (HKLM). On Windows 10 and 11 both give the same CLSID.
        assert_eq!(launcher_clsid(), CLSID_EXECUTE_UNKNOWN);
    }
}
