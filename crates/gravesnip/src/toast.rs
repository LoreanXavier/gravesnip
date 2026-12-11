//! Toast after a capture, with a thumbnail. Clicking it opens the editor.
//!
//! The resident process stays alive, so the in-process Activated event is
//! enough; no COM activator is needed.

use crate::registration::AUMID;
use crate::strings::{tr, S};
use std::path::Path;
use windows::core::{Interface, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
};

pub const WM_APP_TOAST_CLICK: u32 = WM_APP + 20;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Shows the capture toast. `id` comes back in WM_APP_TOAST_CLICK's wParam.
/// Toast for a saved recording (no hero image; the file is a video).
pub fn show_recording(notify: HWND, id: usize, video: &Path) -> windows::core::Result<()> {
    show_xml(
        notify,
        id,
        format!(
            r#"<toast launch="open:{id}" activationType="foreground"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text><text>{}</text></binding></visual><audio silent="true"/></toast>"#,
            esc(tr(S::ToastVideoTitle)),
            esc(tr(S::ToastVideoBody)),
            esc(&video
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default())
        ),
    )
}

pub fn show_capture(
    notify: HWND,
    id: usize,
    image: &Path,
    saved: bool,
    video: bool,
) -> windows::core::Result<()> {
    let (title, body) = match (video, saved) {
        (false, true) => (tr(S::ToastSnipTitle), tr(S::ToastSnipSavedBody)),
        (false, false) => (tr(S::ToastSnipTitle), tr(S::ToastSnipBody)),
        (true, _) => (tr(S::ToastVideoTitle), tr(S::ToastVideoBody)),
    };
    let xml = format!(
        r#"<toast launch="open:{id}" activationType="foreground"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text><image placement="hero" src="{}"/></binding></visual><audio silent="true"/></toast>"#,
        esc(title),
        esc(body),
        esc(&format!(
            "file:///{}",
            image.display().to_string().replace('\\', "/")
        ))
    );
    show_xml(notify, id, xml)
}

/// The lost-default notification: Fix (opens Windows' dialog) and Don't
/// ask again. Clicking the body is Fix too.
pub fn handler_lost_xml() -> String {
    format!(
        r#"<toast launch="handler:fix" activationType="foreground"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions><action content="{}" arguments="handler:fix" activationType="foreground"/><action content="{}" arguments="handler:never" activationType="foreground"/></actions><audio silent="true"/></toast>"#,
        esc(tr(S::HandlerToastTitle)),
        esc(tr(S::HandlerToastBody)),
        esc(tr(S::HandlerToastFix)),
        esc(tr(S::HandlerNeverAsk)),
    )
}

pub fn show_handler_lost(notify: HWND) -> windows::core::Result<()> {
    // Notifications show on the user's screen from any desktop.
    if crate::headless::refuse("toast handler") {
        return Ok(());
    }
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(handler_lost_xml()))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.SetTag(&HSTRING::from("handler"))?;
    let hwnd = notify.0 as isize;
    toast.Activated(&TypedEventHandler::<
        ToastNotification,
        windows::core::IInspectable,
    >::new(move |_, args| {
        let a = args
            .as_ref()
            .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok())
            .and_then(|a| a.Arguments().ok())
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let which = if a == "handler:never" { 2 } else { 1 };
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd as _)),
                crate::app::WM_APP_HANDLER_TOAST,
                WPARAM(which),
                LPARAM(0),
            );
        }
        Ok(())
    }))?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
    // With notifications turned off, Show succeeds and nothing appears:
    // report that, so the caller opens the window instead.
    let setting = notifier.Setting().ok();
    if !toasts_visible(
        setting,
        read_dword(GLOBAL_KEY, GLOBAL_VALUE),
        read_dword(&app_key(), "Enabled"),
    ) {
        crate::metrics::note("toast_hidden", &format!("{setting:?}"));
        return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
    }
    notifier.Show(&toast)
}

const GLOBAL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings";
/// 0 when "Notifications" is off in Settings > System > Notifications.
const GLOBAL_VALUE: &str = "NOC_GLOBAL_SETTING_TOASTS_ENABLED";

fn app_key() -> String {
    format!("{GLOBAL_KEY}\\{AUMID}")
}

/// Whether a toast from us would be seen: the notifier says enabled, and
/// neither the global switch nor our app's switch is off (Windows does not
/// always fold those into `Setting`).
pub fn toasts_visible(
    setting: Option<windows::UI::Notifications::NotificationSetting>,
    global: Option<u32>,
    app: Option<u32>,
) -> bool {
    use windows::UI::Notifications::NotificationSetting;
    setting.is_none_or(|s| s == NotificationSetting::Enabled) && global != Some(0) && app != Some(0)
}

fn read_dword(path: &str, name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut v = 0u32;
    let mut n = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(path),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as _),
            Some(&mut n),
        )
        .ok()
        .ok()?;
    }
    Some(v)
}

fn show_xml(notify: HWND, id: usize, xml: String) -> windows::core::Result<()> {
    // Notifications show on the user's screen from any desktop.
    if crate::headless::refuse("toast") {
        return Ok(());
    }
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.SetTag(&HSTRING::from(format!("snip{id}")))?;
    let hwnd = notify.0 as isize;
    toast.Activated(&TypedEventHandler::<
        ToastNotification,
        windows::core::IInspectable,
    >::new(move |_, args| {
        let _ = args
            .as_ref()
            .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok());
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd as _)),
                WM_APP_TOAST_CLICK,
                WPARAM(id),
                LPARAM(0),
            );
        }
        Ok(())
    }))?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
    notifier.Show(&toast)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_turned_off_count_as_not_visible() {
        use windows::UI::Notifications::NotificationSetting as N;
        assert!(toasts_visible(Some(N::Enabled), None, None));
        assert!(toasts_visible(Some(N::Enabled), Some(1), Some(1)));
        assert!(toasts_visible(None, None, None));
        // Settings > System > Notifications off (seen on a real PC: the
        // notifier still said Enabled).
        assert!(!toasts_visible(Some(N::Enabled), Some(0), None));
        // gravesnip's own switch off.
        assert!(!toasts_visible(Some(N::Enabled), None, Some(0)));
        assert!(!toasts_visible(Some(N::DisabledForUser), None, None));
        assert!(!toasts_visible(
            Some(N::DisabledByGroupPolicy),
            Some(1),
            None
        ));
    }

    #[test]
    fn handler_lost_toast_loads_with_two_actions() {
        let x = handler_lost_xml();
        assert!(x.contains(r#"arguments="handler:fix""#));
        assert!(x.contains(r#"arguments="handler:never""#));
        let doc = XmlDocument::new().unwrap();
        doc.LoadXml(&HSTRING::from(x)).unwrap();
    }
}
