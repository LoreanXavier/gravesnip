//! Toast after a capture, with a thumbnail. Clicking it opens the editor.
//!
//! The resident process stays alive, so the in-process Activated event is
//! enough; no COM activator is needed.

use crate::registration::AUMID;
use crate::strings::{tr, S};
use std::path::Path;
use windows::core::{HSTRING, Interface};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_TOAST_CLICK: u32 = WM_APP + 20;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Shows the capture toast. `id` comes back in WM_APP_TOAST_CLICK's wParam.
pub fn show_capture(notify: HWND, id: usize, image: &Path, saved: bool, video: bool) -> windows::core::Result<()> {
    let (title, body) = match (video, saved) {
        (false, true) => (tr(S::ToastSnipTitle), tr(S::ToastSnipSavedBody)),
        (false, false) => (tr(S::ToastSnipTitle), tr(S::ToastSnipBody)),
        (true, _) => (tr(S::ToastVideoTitle), tr(S::ToastVideoBody)),
    };
    let xml = format!(
        r#"<toast launch="open:{id}" activationType="foreground"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text><image placement="hero" src="{}"/></binding></visual><audio silent="true"/></toast>"#,
        esc(title),
        esc(body),
        esc(&format!("file:///{}", image.display().to_string().replace('\\', "/")))
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.SetTag(&HSTRING::from(format!("snip{id}")))?;
    let hwnd = notify.0 as isize;
    toast.Activated(&TypedEventHandler::<ToastNotification, windows::core::IInspectable>::new(move |_, args| {
        let _ = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok());
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as _)), WM_APP_TOAST_CLICK, WPARAM(id), LPARAM(0));
        }
        Ok(())
    }))?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
    notifier.Show(&toast)
}
