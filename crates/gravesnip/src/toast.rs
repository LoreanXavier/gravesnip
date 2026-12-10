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
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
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
    fn handler_lost_toast_loads_with_two_actions() {
        let x = handler_lost_xml();
        assert!(x.contains(r#"arguments="handler:fix""#));
        assert!(x.contains(r#"arguments="handler:never""#));
        let doc = XmlDocument::new().unwrap();
        doc.LoadXml(&HSTRING::from(x)).unwrap();
    }
}
