//! Test runs never show anything outside gravesnip's own windows.
//!
//! Hidden-desktop tests keep gravesnip's windows off the user's screen,
//! but some things land on the visible desktop whatever desktop the
//! caller runs on: notifications, anything started through the shell
//! (a browser, Explorer, Paint, the Settings app) and Windows' default-app
//! dialog (a COM server that runs as the interactive user). Every one of
//! those goes through `refuse` first.
//!
//! A run counts as a test when it carries a test variable
//! (`GRAVESNIP_TEST_QUIET`, `GRAVESNIP_INSTANCE`, `GRAVESNIP_INSTALL_ROOT`)
//! or when the process is on any desktop other than the visible one
//! (`Default`), so a test that forgets the variables is still covered.

use std::sync::OnceLock;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::StationsAndDesktops::{
    GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
};
use windows::Win32::System::Threading::GetCurrentThreadId;

const TEST_VARS: [&str; 3] = [
    "GRAVESNIP_TEST_QUIET",
    "GRAVESNIP_INSTANCE",
    "GRAVESNIP_INSTALL_ROOT",
];

/// The name of the desktop this process was started on ("Default" for
/// the visible one), read once.
pub fn desktop_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| unsafe {
        let d = GetThreadDesktop(GetCurrentThreadId()).ok()?;
        let mut buf = [0u16; 256];
        let mut needed = 0u32;
        GetUserObjectInformationW(
            HANDLE(d.0),
            UOI_NAME,
            Some(buf.as_mut_ptr() as _),
            (buf.len() * 2) as u32,
            Some(&mut needed),
        )
        .ok()?;
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    })
    .as_deref()
}

/// Whether `name` is the desktop the user sees.
pub fn is_visible_desktop(name: Option<&str>) -> bool {
    // Unknown counts as visible: the variables still guard tests.
    name.is_none_or(|n| n.eq_ignore_ascii_case("Default"))
}

/// True in a test run (see the module comment).
pub fn active() -> bool {
    TEST_VARS.iter().any(|v| std::env::var_os(v).is_some()) || !is_visible_desktop(desktop_name())
}

/// Returns true (and notes `what` in the metrics log) when `what` must
/// not happen because this is a test run.
pub fn refuse(what: &str) -> bool {
    if active() {
        crate::metrics::note("headless_refused", what);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_default_desktop_is_visible() {
        assert!(is_visible_desktop(Some("Default")));
        assert!(is_visible_desktop(Some("default")));
        assert!(is_visible_desktop(None));
        assert!(!is_visible_desktop(Some("gravesnip-tests")));
        assert!(!is_visible_desktop(Some("Winlogon")));
    }

    #[test]
    fn the_desktop_name_is_readable() {
        assert!(desktop_name().is_some_and(|n| !n.is_empty()));
        // Under tests/harness/run-hidden.ps1 this names the hidden desktop
        // (shown with --nocapture), which alone makes `active` true.
        println!(
            "desktop {:?}, test run {}",
            desktop_name(),
            !is_visible_desktop(desktop_name())
        );
    }
}
