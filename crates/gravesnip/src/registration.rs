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

/// The registry root `--register` / `--unregister` work on: HKCU, or
/// `HKCU\<GRAVESNIP_REG_ROOT>` in tests. The bool says whether the caller
/// must close the key.
pub fn cli_root() -> windows::core::Result<(HKEY, bool)> {
    match std::env::var("GRAVESNIP_REG_ROOT") {
        Ok(k) if !k.is_empty() => Ok((crate::install::open_test_root(&k)?, true)),
        _ => Ok((HKEY_CURRENT_USER, false)),
    }
}

/// Writes all handler keys for `exe_path` under `root` (HKCU, or a test
/// key). Safe to run again after the exe moves.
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
    notify_assoc_changed(root);
    Ok(())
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
    notify_assoc_changed(root);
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

/// Writes or removes the sign-in entry. It always names the registered
/// copy (the exe our own ProgID starts) when that exists, so starting a
/// dev, portable or stray copy never moves the sign-in resident to it.
pub fn set_start_at_login(on: bool) {
    let target = run_target_at(HKEY_CURRENT_USER, &exe());
    set_start_at_login_at(HKEY_CURRENT_USER, &target, on)
}

/// The exe the Run entry should start: the registered copy if it exists,
/// else `current`.
pub fn run_target_at(root: HKEY, current: &str) -> String {
    own_exe_at(root)
        .filter(|p| std::path::Path::new(p).is_file())
        .unwrap_or_else(|| current.to_string())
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

/// One value read raw: (key path, value name, type, data).
type RawValue = (String, String, u32, Vec<u8>);
/// A key's subkeys (itself first) and values, or None if it did not exist.
type TreeCopy = Option<(Vec<String>, Vec<RawValue>)>;
/// One value in a shared key: (key path, value name, type and data if it
/// existed).
type ValueCopy = (String, String, Option<(u32, Vec<u8>)>);

/// An exact copy of some keys (with everything under them) and some
/// single values, to put them back as they were when a setup fails
/// halfway (`install::install_with`).
pub(crate) struct Snapshot {
    /// Key path, and its subkeys (all of them, empty ones too) and values.
    trees: Vec<(String, TreeCopy)>,
    values: Vec<ValueCopy>,
}

impl Snapshot {
    pub(crate) fn take(root: HKEY, trees: &[String], values: &[(String, String)]) -> Snapshot {
        Snapshot {
            trees: trees
                .iter()
                .map(|t| {
                    let copy = key_exists(root, t).then(|| {
                        let (mut keys, mut vals) = (Vec::new(), Vec::new());
                        raw_walk(root, t, &mut keys, &mut vals);
                        (keys, vals)
                    });
                    (t.clone(), copy)
                })
                .collect(),
            values: values
                .iter()
                .map(|(k, n)| (k.clone(), n.clone(), read_raw(root, k, n)))
                .collect(),
        }
    }

    /// Puts every key and value back as it was.
    pub(crate) fn restore(&self, root: HKEY) {
        for (path, copy) in &self.trees {
            delete_tree(root, path);
            if let Some((keys, vals)) = copy {
                for k in keys {
                    create_key(root, k);
                }
                for (k, n, ty, d) in vals {
                    set_raw(root, k, n, *ty, d);
                }
            }
        }
        for (k, n, v) in &self.values {
            match v {
                Some((ty, d)) => set_raw(root, k, n, *ty, d),
                None => delete_value(root, k, n),
            }
        }
        notify_assoc_changed(root);
    }
}

fn create_key(root: HKEY, path: &str) {
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(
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
        .is_ok()
        {
            let _ = RegCloseKey(k);
        }
    }
}

fn set_raw(root: HKEY, path: &str, name: &str, ty: u32, data: &[u8]) {
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(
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
        .is_ok()
        {
            let _ = RegSetValueExW(
                k,
                &HSTRING::from(name),
                None,
                REG_VALUE_TYPE(ty),
                Some(data),
            );
            let _ = RegCloseKey(k);
        }
    }
}

fn read_raw(root: HKEY, path: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    unsafe {
        let mut k = HKEY::default();
        RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k)
            .ok()
            .ok()?;
        let n = HSTRING::from(name);
        let mut ty = REG_VALUE_TYPE(0);
        let mut len = 0u32;
        let mut out = None;
        if RegQueryValueExW(k, &n, None, Some(&mut ty), None, Some(&mut len)).is_ok() {
            let mut d = vec![0u8; len as usize];
            if RegQueryValueExW(
                k,
                &n,
                None,
                Some(&mut ty),
                Some(d.as_mut_ptr()),
                Some(&mut len),
            )
            .is_ok()
            {
                d.truncate(len as usize);
                out = Some((ty.0, d));
            }
        }
        let _ = RegCloseKey(k);
        out
    }
}

/// Every key under `path` (itself included) and every value, raw.
fn raw_walk(root: HKEY, path: &str, keys: &mut Vec<String>, vals: &mut Vec<RawValue>) {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k).is_err() {
            return;
        }
        keys.push(path.to_string());
        let mut i = 0u32;
        loop {
            let mut name = vec![0u16; 16384];
            let mut nlen = name.len() as u32;
            let mut ty = 0u32;
            let mut data = vec![0u8; 65536];
            let mut dlen = data.len() as u32;
            if RegEnumValueW(
                k,
                i,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut nlen,
                None,
                Some(&mut ty),
                Some(data.as_mut_ptr()),
                Some(&mut dlen),
            )
            .is_err()
            {
                break;
            }
            data.truncate(dlen as usize);
            vals.push((
                path.to_string(),
                String::from_utf16_lossy(&name[..nlen as usize]),
                ty,
                data,
            ));
            i += 1;
        }
        let mut subs = Vec::new();
        let mut j = 0u32;
        loop {
            let mut name = vec![0u16; 512];
            let mut nlen = name.len() as u32;
            if RegEnumKeyExW(
                k,
                j,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut nlen,
                None,
                None,
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            subs.push(String::from_utf16_lossy(&name[..nlen as usize]));
            j += 1;
        }
        let _ = RegCloseKey(k);
        for s in subs {
            raw_walk(root, &format!("{path}\\{s}"), keys, vals);
        }
    }
}

/// What `register_at` and `set_start_at_login_at` may write, for a
/// `Snapshot`: whole keys, then single values in shared keys.
pub(crate) fn handler_scope() -> (Vec<String>, Vec<(String, String)>) {
    let mut trees: Vec<String> = [PROGID_CLIP, PROGID_SKETCH, PROGID_IMAGE]
        .iter()
        .map(|id| format!("Software\\Classes\\{id}"))
        .collect();
    trees.extend(crate::legacy::alias_keys());
    trees.push("Software\\LoreanXavier\\gravesnip".into());
    trees.push(format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    let mut values = vec![
        (REGISTERED_APPS.to_string(), APP_NAME.to_string()),
        (RUN.to_string(), APP_NAME.to_string()),
    ];
    for ext in IMAGE_EXTS {
        values.push((
            format!("Software\\Classes\\{ext}\\OpenWithProgids"),
            PROGID_IMAGE.to_string(),
        ));
    }
    (trees, values)
}

/// Tells the shell the associations changed. Only for the real HKCU: a
/// test root changes nothing the shell reads.
fn notify_assoc_changed(root: HKEY) {
    if root == HKEY_CURRENT_USER {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

/// Calls `f(path, value name, data)` for every value under `path`,
/// subkeys included (tests and diagnostics; REG_SZ and REG_DWORD as text,
/// other types as hex).
#[allow(dead_code)]
pub(crate) fn walk(root: HKEY, path: &str, f: &mut dyn FnMut(&str, &str, &str)) {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k).is_err() {
            return;
        }
        let mut i = 0u32;
        loop {
            let mut name = vec![0u16; 16384];
            let mut nlen = name.len() as u32;
            let mut ty = 0u32;
            let mut data = vec![0u8; 65536];
            let mut dlen = data.len() as u32;
            if RegEnumValueW(
                k,
                i,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut nlen,
                None,
                Some(&mut ty),
                Some(data.as_mut_ptr()),
                Some(&mut dlen),
            )
            .is_err()
            {
                break;
            }
            let n = String::from_utf16_lossy(&name[..nlen as usize]);
            let d = &data[..dlen as usize];
            let v = match REG_VALUE_TYPE(ty) {
                REG_SZ | REG_EXPAND_SZ => {
                    let w: Vec<u16> = d
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| u16::from_le_bytes(*c))
                        .take_while(|c| *c != 0)
                        .collect();
                    String::from_utf16_lossy(&w)
                }
                REG_DWORD if d.len() == 4 => {
                    u32::from_le_bytes([d[0], d[1], d[2], d[3]]).to_string()
                }
                _ => d.iter().map(|b| format!("{b:02x}")).collect(),
            };
            f(path, &n, &v);
            i += 1;
        }
        let mut subs = Vec::new();
        let mut j = 0u32;
        loop {
            let mut name = vec![0u16; 512];
            let mut nlen = name.len() as u32;
            if RegEnumKeyExW(
                k,
                j,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut nlen,
                None,
                None,
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            subs.push(String::from_utf16_lossy(&name[..nlen as usize]));
            j += 1;
        }
        let _ = RegCloseKey(k);
        for s in subs {
            walk(root, &format!("{path}\\{s}"), f);
        }
    }
}

/// ProgID Windows will use right now for a protocol.
/// Test hook: a test instance (GRAVESNIP_INSTANCE) with
/// `GRAVESNIP_TEST_HANDLER=<progid>` gets that answer instead, because the
/// real one (UserChoice) cannot be sandboxed.
pub fn current_handler(protocol: &str) -> Option<String> {
    if std::env::var_os("GRAVESNIP_INSTANCE").is_some() {
        if let Ok(h) = std::env::var("GRAVESNIP_TEST_HANDLER") {
            return (!h.is_empty()).then_some(h);
        }
    }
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

/// Whether Win+Shift+S opens gravesnip: the ms-screenclip default is our
/// ProgID, or a legacy alias of ours that opens the registered copy (see
/// `legacy`). Judged against the registered copy, not this process's exe,
/// so a dev or portable copy running next to the installed one gives the
/// same answer as the installed one.
pub fn is_default_handler() -> bool {
    is_default_handler_at(
        HKEY_CURRENT_USER,
        current_handler("ms-screenclip").as_deref(),
    )
}

/// `is_default_handler` for a given current default under a given root.
pub fn is_default_handler_at(root: HKEY, current: Option<&str>) -> bool {
    let own = own_exe_at(root).unwrap_or_else(exe);
    gravesnip_core::handler::is_ours(current, PROGID_CLIP, |p| {
        crate::legacy::alias_resolves_to(root, p, &own)
    })
}

/// Settings > Apps > Default apps > gravesnip. Clicking MS-SCREENCLIP
/// there opens the same Windows dialog as `defaults::open_picker`.
pub fn default_apps_page_uri() -> String {
    format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}")
}

/// Opens our app's page in Default apps (the fallback of the one-click
/// picker). Windows does not let apps set the default themselves.
pub fn open_default_apps_page() {
    shell_open(&default_apps_page_uri());
}

/// Opens a URL, folder or `ms-settings:` page through the shell. Whatever
/// opens lands on the visible desktop, so a test run never does it.
pub fn shell_open(target: &str) {
    if crate::headless::refuse(&format!("shell open {target}")) {
        return;
    }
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
    use super::*;

    struct Root {
        key: String,
        root: HKEY,
        dir: std::path::PathBuf,
    }

    impl Root {
        fn new(name: &str) -> Root {
            let id = std::process::id();
            let key = format!("Software\\gravesnip-test\\reg-ut-{name}-{id}");
            let dir = std::env::temp_dir().join(format!("gravesnip-reg-ut-{name}-{id}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Root {
                root: crate::install::open_test_root(&key).unwrap(),
                key,
                dir,
            }
        }
        fn exe(&self, sub: &str) -> std::path::PathBuf {
            let p = self.dir.join(sub).join("gravesnip.exe");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"MZ").unwrap();
            p
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.root);
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(self.key.as_str()));
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(self.key.as_str()));
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn run_entry_names_the_registered_copy() {
        let r = Root::new("run");
        let installed = r.exe("installed");
        let dev = r.exe("dev").display().to_string();
        // Nothing registered: the copy that asks.
        assert_eq!(run_target_at(r.root, &dev), dev);
        register_at(r.root, &installed).unwrap();
        // A dev copy writing the entry still names the installed one.
        assert_eq!(run_target_at(r.root, &dev), installed.display().to_string());
        // The registered exe is gone: the copy that asks.
        std::fs::remove_file(&installed).unwrap();
        assert_eq!(run_target_at(r.root, &dev), dev);
    }

    #[test]
    fn default_is_judged_against_the_registered_copy() {
        let r = Root::new("default");
        let installed = r.exe("installed");
        register_at(r.root, &installed).unwrap();
        assert!(is_default_handler_at(r.root, Some(PROGID_CLIP)));
        assert!(!is_default_handler_at(
            r.root,
            Some("AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62")
        ));
        assert!(!is_default_handler_at(r.root, None));
        // A legacy alias counts only while it opens the registered copy.
        let alias = "Software\\Classes\\snip-rs.screenclip";
        set_str(
            r.root,
            &format!("{alias}\\Application"),
            Some("AppUserModelID"),
            AUMID,
        )
        .unwrap();
        set_str(
            r.root,
            &format!("{alias}\\shell\\open\\command"),
            None,
            &format!("\"{}\" \"%1\"", installed.display()),
        )
        .unwrap();
        assert!(is_default_handler_at(r.root, Some("snip-rs.screenclip")));
        set_str(
            r.root,
            &format!("{alias}\\shell\\open\\command"),
            None,
            "\"C:\\elsewhere\\gravesnip.exe\" \"%1\"",
        )
        .unwrap();
        assert!(!is_default_handler_at(r.root, Some("snip-rs.screenclip")));
    }

    #[test]
    fn walk_lists_values_and_subkeys() {
        let r = Root::new("walk");
        set_str(r.root, "A", Some("x"), "1").unwrap();
        set_dword(r.root, "A\\B", "y", 7).unwrap();
        let mut seen = Vec::new();
        walk(r.root, "A", &mut |p, n, v| {
            seen.push(format!("{p}|{n}|{v}"))
        });
        seen.sort();
        assert_eq!(seen, vec!["A\\B|y|7".to_string(), "A|x|1".to_string()]);
    }

    #[test]
    fn parses_registered_exe() {
        assert_eq!(
            super::registered_exe(r#""C:\a b\gravesnip.exe" "%1""#).as_deref(),
            Some(r"C:\a b\gravesnip.exe")
        );
        assert_eq!(super::registered_exe("garbage"), None);
    }
}
