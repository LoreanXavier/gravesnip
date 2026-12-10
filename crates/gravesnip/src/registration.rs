//! Per-user registration as an `ms-screenclip` / `ms-screensketch` handler.
//!
//! Everything goes under HKCU, so no admin rights are needed. We never
//! write `UserChoice`: Windows protects it with a hash. The user picks us
//! in the system chooser or in Settings > Apps > Default apps.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;

pub const APP_NAME: &str = "gravesnip";
pub const PROGID_CLIP: &str = "gravesnip.screenclip";
pub const PROGID_SKETCH: &str = "gravesnip.screensketch";
pub const PROGID_IMAGE: &str = "gravesnip.image";
pub const CAPS: &str = "Software\\LoreanXavier\\gravesnip\\Capabilities";
pub const AUMID: &str = "LoreanXavier.gravesnip";
pub(crate) const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
pub(crate) const REGISTERED_APPS: &str = "Software\\RegisteredApplications";
/// Extensions whose OpenWithProgids list our image ProgID.
pub(crate) const IMAGE_EXTS: [&str; 5] = [".png", ".jpg", ".jpeg", ".gif", ".bmp"];

pub(crate) fn set_str(
    root: HKEY,
    path: &str,
    name: Option<&str>,
    value: &str,
) -> windows::core::Result<()> {
    unsafe {
        let mut k = HKEY::default();
        RegCreateKeyExW(
            root,
            &HSTRING::from(path),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut k,
            None,
        )
        .ok()?;
        let v: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
        let n = name.map(HSTRING::from);
        let r = RegSetValueExW(
            k,
            n.as_ref()
                .map(|h| PCWSTR(h.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            None,
            REG_SZ,
            Some(bytes),
        );
        let _ = RegCloseKey(k);
        r.ok()
    }
}

pub(crate) fn set_dword(
    root: HKEY,
    path: &str,
    name: &str,
    value: u32,
) -> windows::core::Result<()> {
    unsafe {
        let mut k = HKEY::default();
        RegCreateKeyExW(
            root,
            &HSTRING::from(path),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut k,
            None,
        )
        .ok()?;
        let r = RegSetValueExW(
            k,
            &HSTRING::from(name),
            None,
            REG_DWORD,
            Some(&value.to_le_bytes()),
        );
        let _ = RegCloseKey(k);
        r.ok()
    }
}

pub(crate) fn delete_tree(root: HKEY, path: &str) {
    unsafe {
        let _ = RegDeleteTreeW(root, &HSTRING::from(path));
        let _ = RegDeleteKeyW(root, &HSTRING::from(path));
    }
}

pub(crate) fn delete_value(root: HKEY, path: &str, name: &str) {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_WRITE, &mut k).is_ok() {
            let _ = RegDeleteValueW(k, &HSTRING::from(name));
            let _ = RegCloseKey(k);
        }
    }
}

pub fn read_str(root: HKEY, path: &str, name: Option<&str>) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 2048];
        let mut n = (buf.len() * 2) as u32;
        let nm = name.map(HSTRING::from);
        RegGetValueW(
            root,
            &HSTRING::from(path),
            nm.as_ref()
                .map(|h| PCWSTR(h.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut n),
        )
        .ok()
        .ok()?;
        let len = (n as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

fn exe() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

pub(crate) fn progid(
    root: HKEY,
    id: &str,
    desc: &str,
    exe: &str,
    url: bool,
) -> windows::core::Result<()> {
    let base = format!("Software\\Classes\\{id}");
    set_str(root, &base, None, desc)?;
    if url {
        set_str(root, &base, Some("URL Protocol"), "")?;
    }
    set_str(
        root,
        &format!("{base}\\DefaultIcon"),
        None,
        &format!("\"{exe}\",0"),
    )?;
    set_str(
        root,
        &format!("{base}\\Application"),
        Some("ApplicationName"),
        APP_NAME,
    )?;
    set_str(
        root,
        &format!("{base}\\Application"),
        Some("AppUserModelID"),
        AUMID,
    )?;
    set_str(
        root,
        &format!("{base}\\shell\\open\\command"),
        None,
        &format!("\"{exe}\" \"%1\""),
    )
}

/// Writes all handler keys. Safe to run again after the exe moves.
pub fn register() -> windows::core::Result<()> {
    register_at(HKEY_CURRENT_USER, std::path::Path::new(&exe()))
}

/// `register` for a given exe under a given root (HKCU, or a test key).
pub fn register_at(root: HKEY, exe_path: &std::path::Path) -> windows::core::Result<()> {
    let exe = exe_path.display().to_string();
    let exe = exe.as_str();
    progid(
        root,
        PROGID_CLIP,
        "URL:ms-screenclip (gravesnip)",
        exe,
        true,
    )?;
    progid(
        root,
        PROGID_SKETCH,
        "URL:ms-screensketch (gravesnip)",
        exe,
        true,
    )?;
    progid(root, PROGID_IMAGE, "Image (gravesnip)", exe, false)?;
    set_str(root, CAPS, Some("ApplicationName"), APP_NAME)?;
    set_str(
        root,
        CAPS,
        Some("ApplicationDescription"),
        "Screen capture and screen recording",
    )?;
    set_str(root, CAPS, Some("ApplicationIcon"), &format!("\"{exe}\",0"))?;
    set_str(
        root,
        &format!("{CAPS}\\URLAssociations"),
        Some("ms-screenclip"),
        PROGID_CLIP,
    )?;
    set_str(
        root,
        &format!("{CAPS}\\URLAssociations"),
        Some("ms-screensketch"),
        PROGID_SKETCH,
    )?;
    for ext in IMAGE_EXTS {
        set_str(
            root,
            &format!("{CAPS}\\FileAssociations"),
            Some(ext),
            PROGID_IMAGE,
        )?;
        set_str(
            root,
            &format!("Software\\Classes\\{ext}\\OpenWithProgids"),
            Some(PROGID_IMAGE),
            "",
        )?;
    }
    set_str(root, REGISTERED_APPS, Some(APP_NAME), CAPS)?;
    // App identity for toasts from an unpackaged process.
    let aumid = format!("Software\\Classes\\AppUserModelId\\{AUMID}");
    set_str(root, &aumid, Some("DisplayName"), APP_NAME)?;
    let icon = exe_path
        .parent()
        .map(|d| d.join("app.png"))
        .filter(|p| p.exists());
    if let Some(i) = icon {
        set_str(root, &aumid, Some("IconUri"), &i.display().to_string())?;
    }
    // Legacy aliases of the old name that the user's Default apps choice
    // still names: kept, pointed at this exe (see `legacy`).
    crate::legacy::apply_aliases(root, exe_path)?;
    notify_assoc_changed();
    Ok(())
}

pub fn unregister() {
    unregister_at(HKEY_CURRENT_USER)
}

/// Removes everything `register_at` and `set_start_at_login_at` wrote.
pub fn unregister_at(root: HKEY) {
    for id in [PROGID_CLIP, PROGID_SKETCH, PROGID_IMAGE] {
        delete_tree(root, &format!("Software\\Classes\\{id}"));
    }
    crate::legacy::remove_aliases(root);
    for ext in IMAGE_EXTS {
        delete_value(
            root,
            &format!("Software\\Classes\\{ext}\\OpenWithProgids"),
            PROGID_IMAGE,
        );
    }
    delete_tree(root, "Software\\LoreanXavier\\gravesnip");
    delete_value(root, REGISTERED_APPS, APP_NAME);
    delete_tree(root, &format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    set_start_at_login_at(root, "", false);
    notify_assoc_changed();
}

/// True when the handler registration needs repair at startup: ours is
/// missing or points at an exe that no longer exists, or something of the
/// old name needs migrating, including a legacy alias that points at
/// another exe than ours (see `legacy::needs_migration`).
pub fn registration_is_dangling() -> bool {
    registration_is_dangling_at(HKEY_CURRENT_USER)
}

pub fn registration_is_dangling_at(root: HKEY) -> bool {
    own_registration_is_dangling_at(root) || crate::legacy::needs_migration(root)
}

/// Our own handler registration only: missing, or its exe is gone.
pub fn own_registration_is_dangling_at(root: HKEY) -> bool {
    own_exe_at(root).is_none_or(|p| !std::path::Path::new(&p).exists())
}

/// The exe our own ms-screenclip ProgID starts.
pub fn own_exe_at(root: HKEY) -> Option<String> {
    read_str(
        root,
        &format!("Software\\Classes\\{PROGID_CLIP}\\shell\\open\\command"),
        None,
    )
    .and_then(|cmd| registered_exe(&cmd))
}

/// Whether a key exists under `root`.
pub(crate) fn key_exists(root: HKEY, path: &str) -> bool {
    unsafe {
        let mut k = HKEY::default();
        let ok = RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k).is_ok();
        if ok {
            let _ = RegCloseKey(k);
        }
        ok
    }
}

/// The exe path out of a `"C:\path\gravesnip.exe" "%1"` command line.
pub(crate) fn registered_exe(cmd: &str) -> Option<String> {
    let rest = cmd.trim().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

pub fn set_start_at_login(on: bool) {
    set_start_at_login_at(HKEY_CURRENT_USER, &exe(), on)
}

pub fn set_start_at_login_at(root: HKEY, exe: &str, on: bool) {
    if on {
        let _ = set_str(
            root,
            RUN,
            Some(APP_NAME),
            &format!("\"{exe}\" --background"),
        );
    } else {
        delete_value(root, RUN, APP_NAME);
    }
}

pub fn starts_at_login() -> bool {
    read_str(HKEY_CURRENT_USER, RUN, Some(APP_NAME)).is_some()
}

fn notify_assoc_changed() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// ProgID Windows will use right now for a protocol.
pub fn current_handler(protocol: &str) -> Option<String> {
    unsafe {
        let reg: IApplicationAssociationRegistration = CoCreateInstance(
            &ApplicationAssociationRegistration,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .ok()?;
        let p = reg
            .QueryCurrentDefault(&HSTRING::from(protocol), AT_URLPROTOCOL, AL_EFFECTIVE)
            .ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Our ProgID, or a legacy alias that opens this exe (see `legacy`).
pub fn is_default_handler() -> bool {
    current_handler("ms-screenclip").is_some_and(|h| {
        h == PROGID_CLIP || crate::legacy::alias_resolves_to(HKEY_CURRENT_USER, &h, &exe())
    })
}

/// Opens Settings on our app's Default apps page, where the user picks us
/// for ms-screenclip. Windows does not let apps set this themselves.
pub fn open_default_apps_page() {
    let uri = format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}");
    shell_open(&uri);
}

pub fn shell_open(target: &str) {
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

#[allow(dead_code)]
fn _keep(_: HWND) {}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_registered_exe() {
        assert_eq!(
            super::registered_exe(r#""C:\a b\gravesnip.exe" "%1""#).as_deref(),
            Some(r"C:\a b\gravesnip.exe")
        );
        assert_eq!(super::registered_exe("garbage"), None);
    }
}
