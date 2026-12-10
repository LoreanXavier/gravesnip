//! Update check: at most once a day, if "Check for updates" is on, ask
//! GitHub for the latest release and show a notification when it is newer.
//! This is the app's only network request. Nothing is sent beyond the
//! request itself (User-Agent `gravesnip/<version>`).

use crate::registration::AUMID;
use crate::strings::{tr, S};
use gravesnip_core::update::{self, Release};
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::Uri;
use windows::Web::Http::HttpClient;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Wait after start so the check never competes with sign-in or the first capture.
const FIRST_DELAY: std::time::Duration = std::time::Duration::from_secs(120);
const RECHECK: std::time::Duration = std::time::Duration::from_secs(60 * 60);

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Starts the background checker in the resident process.
pub fn start() {
    if [
        "GRAVESNIP_INSTANCE",
        "GRAVESNIP_TEST_QUIET",
        "GRAVESNIP_NO_UPDATE_CHECK",
    ]
    .iter()
    .any(|v| std::env::var_os(v).is_some())
    {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("gravesnip update".into())
        .spawn(|| {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_MULTITHREADED,
                );
            }
            std::thread::sleep(FIRST_DELAY);
            loop {
                tick();
                std::thread::sleep(RECHECK);
            }
        });
}

fn tick() {
    let s = crate::app::settings();
    let now = now_secs();
    if !s.check_for_updates || !update::is_due(now, s.last_update_check) {
        return;
    }
    // Recorded before the request so a failing network is not retried
    // more than once a day either.
    crate::app::update_settings(|s| s.last_update_check = now);
    let Ok(Some(json)) = fetch_latest() else {
        return;
    };
    let Some(r) = update::newer_release(&json, VERSION) else {
        return;
    };
    if s.update_notified.as_deref() == Some(r.version.as_str()) {
        return;
    }
    if show(&r).is_ok() {
        crate::app::update_settings(|s| s.update_notified = Some(r.version.clone()));
    }
}

/// GET releases/latest. Ok(None) for any non-success status (404 while
/// the repository has no release yet).
pub fn fetch_latest() -> windows::core::Result<Option<String>> {
    let client = HttpClient::new()?;
    let h = client.DefaultRequestHeaders()?;
    // GitHub's API rejects requests without a User-Agent.
    h.UserAgent()?
        .TryParseAdd(&HSTRING::from(format!("gravesnip/{VERSION}")))?;
    h.Accept()?
        .TryParseAdd(&HSTRING::from("application/vnd.github+json"))?;
    let resp = client
        .GetAsync(&Uri::CreateUri(&HSTRING::from(update::LATEST_URL))?)?
        .join()?;
    if !resp.IsSuccessStatusCode()? {
        return Ok(None);
    }
    let body = resp.Content()?.ReadAsStringAsync()?.join()?;
    Ok(Some(body.to_string_lossy()))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Protocol activation: Windows opens the release page itself when the
/// notification is clicked, even after gravesnip has exited.
fn toast_xml(r: &Release) -> String {
    format!(
        r#"<toast activationType="protocol" launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><audio silent="true"/></toast>"#,
        esc(&r.url),
        esc(&tr(S::UpdateTitle).replace("{v}", &r.version)),
        esc(tr(S::UpdateBody)),
    )
}

fn show(r: &Release) -> windows::core::Result<()> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(toast_xml(r)))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.SetTag(&HSTRING::from("update"))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_xml_loads_and_carries_the_release_url() {
        let r = Release {
            version: "1.2.0".into(),
            url: "https://github.com/LoreanXavier/gravesnip/releases/tag/v1.2.0".into(),
        };
        let x = toast_xml(&r);
        assert!(
            x.contains(r#"launch="https://github.com/LoreanXavier/gravesnip/releases/tag/v1.2.0""#)
        );
        assert!(x.contains("1.2.0"));
        assert!(!x.contains("{v}"));
        let doc = XmlDocument::new().unwrap();
        doc.LoadXml(&HSTRING::from(x)).unwrap();
    }

    /// Talks to api.github.com; run by hand with `--ignored`.
    #[test]
    #[ignore]
    fn live_latest_request() {
        let r = fetch_latest().expect("request failed");
        eprintln!("releases/latest: {r:?}");
        if let Some(j) = r {
            eprintln!("newer: {:?}", update::newer_release(&j, VERSION));
        }
    }
}
