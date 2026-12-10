//! Per-user installer built into the exe. No admin rights: files go to
//! `%LOCALAPPDATA%\Programs\gravesnip`, everything else under HKCU.
//!
//! - `--install [--quiet]` copies the exe, writes the resources it carries
//!   (resources.pri, app.png), registers the handler, adds a Start menu
//!   shortcut and an Uninstall entry, then starts the installed copy
//!   (unless `--quiet`).
//! - `--uninstall [--quiet] [--purge]` undoes all of that. Settings stay
//!   unless `--purge` is given.
//! - An exe whose name ends in `-setup` (the release download) installs
//!   itself when started without arguments.
//!
//! Tests: `GRAVESNIP_INSTALL_ROOT=<dir>` stands in for `%LOCALAPPDATA%` and
//! the Start menu, and `GRAVESNIP_REG_ROOT=<subkey of HKCU>` takes the place
//! of HKCU (default `Software\gravesnip-test` whenever the install root is
//! overridden), so nothing touches the real profile.

use crate::registration::{self, APP_NAME};
use crate::strings::{tr, S};
use gravesnip_core::settings::{Settings, PORTABLE_MARKER};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const EXE_NAME: &str = "gravesnip.exe";
pub const UNINSTALL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\gravesnip";
const PUBLISHER: &str = "LoreanXavier";
const WINUI_FAMILY: &str = "Microsoft.UI.Xaml.2.8_8wekyb3d8bbwe";

/// Built by build.rs (makepri); empty if makepri was not available.
const PRI: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/resources.pri"));
/// Our app icon, used by toasts (registration::register_at looks for it).
const ICON_PNG: &[u8] = include_bytes!("../res/app-256.png");

/// Where an installation lives. Built from the environment in `main`, or
/// by hand in tests. `GRAVESNIP_DATA_DIR` replaces `data_dir`, as in the app.
pub struct Layout {
    pub install_dir: PathBuf,
    pub start_menu_dir: PathBuf,
    /// Settings and temp files (`%LOCALAPPDATA%\gravesnip`).
    pub data_dir: PathBuf,
    pub root: HKEY,
    owns_root: bool,
}

impl Drop for Layout {
    fn drop(&mut self) {
        if self.owns_root {
            unsafe {
                let _ = RegCloseKey(self.root);
            }
        }
    }
}

/// Opens (creates) `HKCU\<subkey>` to stand in for HKCU.
pub fn open_test_root(subkey: &str) -> windows::core::Result<HKEY> {
    unsafe {
        let mut k = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_ALL_ACCESS,
            None,
            &mut k,
            None,
        )
        .ok()?;
        Ok(k)
    }
}

impl Layout {
    pub fn new(local: &Path, start_menu: &Path, root: HKEY, owns_root: bool) -> Layout {
        Layout {
            install_dir: local.join("Programs").join(APP_NAME),
            start_menu_dir: start_menu.to_path_buf(),
            data_dir: local.join(APP_NAME),
            root,
            owns_root,
        }
    }

    pub fn from_env() -> windows::core::Result<Layout> {
        let mut l = Self::from_env_roots()?;
        // Same override the app uses, so --purge removes what tests wrote.
        if let Some(d) = std::env::var_os("GRAVESNIP_DATA_DIR") {
            l.data_dir = PathBuf::from(d);
        }
        Ok(l)
    }

    fn from_env_roots() -> windows::core::Result<Layout> {
        match std::env::var_os("GRAVESNIP_INSTALL_ROOT") {
            Some(r) => {
                let r = PathBuf::from(r);
                let key = std::env::var("GRAVESNIP_REG_ROOT")
                    .unwrap_or_else(|_| "Software\\gravesnip-test".into());
                let root = open_test_root(&key)?;
                Ok(Layout::new(
                    &r,
                    &r.join("Start Menu").join("Programs"),
                    root,
                    true,
                ))
            }
            None => {
                let local = crate::app::local_app_data();
                let programs = crate::app::known_folder(&FOLDERID_Programs).ok_or_else(|| {
                    windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
                })?;
                Ok(Layout::new(&local, &programs, HKEY_CURRENT_USER, false))
            }
        }
    }

    pub fn exe(&self) -> PathBuf {
        self.install_dir.join(EXE_NAME)
    }

    pub fn shortcut(&self) -> PathBuf {
        self.start_menu_dir.join(format!("{APP_NAME}.lnk"))
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    fn log(&self, line: &str) {
        let _ = std::fs::create_dir_all(&self.data_dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.data_dir.join("install.log"))
        {
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let _ = writeln!(
                f,
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {line}",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
            );
        }
    }
}

/// The release download is named `gravesnip-<ver>-x64-setup.exe`.
pub fn is_setup_name(exe: &Path) -> bool {
    exe.file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|s| s == "setup" || s.ends_with("-setup"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x
            .to_string_lossy()
            .eq_ignore_ascii_case(&y.to_string_lossy()),
        _ => false,
    }
}

/// Copies over `dst` even if it is running: a running exe cannot be
/// overwritten but can be renamed, so the old one is moved aside.
fn copy_replacing(src: &Path, dst: &Path) -> std::io::Result<()> {
    if std::fs::copy(src, dst).is_ok() {
        return Ok(());
    }
    let dir = dst.parent().unwrap_or(Path::new("."));
    let aside = (0..100)
        .map(|i| dir.join(format!("{EXE_NAME}.old{i}")))
        .find(|p| !p.exists() || std::fs::remove_file(p).is_ok())
        .ok_or_else(|| std::io::Error::other("no free name for the old exe"))?;
    std::fs::rename(dst, &aside)?;
    std::fs::copy(src, dst).map(|_| ())
}

fn dir_size_kb(dir: &Path) -> u32 {
    let bytes: u64 = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0);
    bytes.div_ceil(1024).min(u32::MAX as u64) as u32
}

fn create_shortcut(lnk: &Path, target: &Path) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(d) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(d.as_os_str()))?;
        }
        link.SetDescription(&HSTRING::from("Screen capture and screen recording"))?;
        link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        if let Some(d) = lnk.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(lnk.as_os_str()), true)
    }
}

fn write_uninstall_key(l: &Layout) -> windows::core::Result<()> {
    let exe = l.exe().display().to_string();
    let k = UNINSTALL_KEY;
    let s = |n: &str, v: &str| registration::set_str(l.root, k, Some(n), v);
    s("DisplayName", APP_NAME)?;
    s("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    s("Publisher", PUBLISHER)?;
    s("DisplayIcon", &format!("{exe},0"))?;
    s("InstallLocation", &l.install_dir.display().to_string())?;
    s("UninstallString", &format!("\"{exe}\" --uninstall"))?;
    s(
        "QuietUninstallString",
        &format!("\"{exe}\" --uninstall --quiet"),
    )?;
    s("URLInfoAbout", crate::ui::settings::REPO)?;
    registration::set_dword(l.root, k, "NoModify", 1)?;
    registration::set_dword(l.root, k, "NoRepair", 1)?;
    registration::set_dword(l.root, k, "EstimatedSize", dir_size_kb(&l.install_dir))
}

/// Installs `src` into `l`. Does not start anything.
pub fn install(l: &Layout, src: &Path) -> Result<(), String> {
    // Before the first log line, which creates the data folder.
    let old_running = crate::legacy::old_resident_running();
    crate::legacy::migrate_data(&l.data_dir, old_running);
    for line in crate::legacy::remove_old_installation(
        l.root,
        &l.install_dir,
        &l.start_menu_dir,
        src,
        old_running,
    ) {
        l.log(&line);
    }
    let target = l.exe();
    std::fs::create_dir_all(&l.install_dir)
        .map_err(|e| format!("create {}: {e}", l.install_dir.display()))?;
    if same_file(src, &target) {
        l.log("running from the install folder; files left as they are");
    } else {
        copy_replacing(src, &target).map_err(|e| format!("copy to {}: {e}", target.display()))?;
    }
    if PRI.is_empty() {
        l.log("this build carries no resources.pri (makepri was missing)");
    } else {
        std::fs::write(l.install_dir.join("resources.pri"), PRI)
            .map_err(|e| format!("write resources.pri: {e}"))?;
    }
    let _ = std::fs::write(l.install_dir.join("app.png"), ICON_PNG);
    // An installed copy is never portable.
    let _ = std::fs::remove_file(l.install_dir.join(PORTABLE_MARKER));

    registration::register_at(l.root, &target).map_err(|e| format!("register: {e}"))?;
    let settings = Settings::load(&l.settings_path());
    registration::set_start_at_login_at(
        l.root,
        &target.display().to_string(),
        settings.start_at_login,
    );
    create_shortcut(&l.shortcut(), &target).map_err(|e| format!("shortcut: {e}"))?;
    write_uninstall_key(l).map_err(|e| format!("uninstall entry: {e}"))?;
    l.log(&format!(
        "installed {} to {}",
        env!("CARGO_PKG_VERSION"),
        target.display()
    ));
    Ok(())
}

/// What `uninstall` could not do right away.
#[derive(Debug, PartialEq, Eq)]
pub enum Removal {
    Done,
    /// The running exe is inside the folder: the caller must call
    /// `schedule_delete` right before exiting (after any dialog).
    Deferred,
}

/// Removes an installation. `running` is the current exe: if it lives in
/// the install folder, everything else is removed and `Removal::Deferred`
/// tells the caller to schedule the folder's deletion.
pub fn uninstall(l: &Layout, purge: bool, running: &Path) -> Result<Removal, String> {
    registration::unregister_at(l.root);
    unsafe {
        // Only goes if nothing else of ours is left under it.
        let _ = RegDeleteKeyW(l.root, &HSTRING::from("Software\\LoreanXavier"));
    }
    registration::delete_tree(l.root, UNINSTALL_KEY);
    let _ = std::fs::remove_file(l.shortcut());
    // Only a folder named gravesnip, whatever GRAVESNIP_DATA_DIR says, so a
    // stray override (say, %TEMP%) is never wiped.
    if purge && l.data_dir.file_name().is_some_and(|n| n == APP_NAME) {
        let _ = std::fs::remove_dir_all(&l.data_dir);
    } else if purge {
        l.log("--purge skipped: the data folder is not named gravesnip");
    } else {
        l.log("uninstalled; settings kept");
    }
    // Only ever delete the folder we install to, and only if it is ours.
    let dir = &l.install_dir;
    if dir.file_name().is_none_or(|n| n != APP_NAME) || !dir.exists() {
        return Ok(Removal::Done);
    }
    let inside = running
        .canonicalize()
        .ok()
        .zip(dir.canonicalize().ok())
        .is_some_and(|(r, d)| r.starts_with(d));
    if !inside {
        return std::fs::remove_dir_all(dir)
            .map(|_| Removal::Done)
            .map_err(|e| format!("delete {}: {e}", dir.display()));
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if same_file(&p, running) {
                continue;
            }
            let _ = if p.is_dir() {
                std::fs::remove_dir_all(&p)
            } else {
                std::fs::remove_file(&p)
            };
        }
    }
    Ok(Removal::Deferred)
}

/// A running exe cannot delete itself, and MoveFileEx's delete-on-reboot
/// needs admin rights. A hidden cmd waits a few seconds (ping) for us to
/// exit, then removes the folder.
pub fn schedule_delete(dir: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let d = dir.display().to_string();
    let cmd = format!(
        "/d /c for /l %i in (1,1,15) do (ping -n 2 127.0.0.1 >nul & rmdir /s /q \"{d}\" 2>nul & if not exist \"{d}\" exit /b 0)"
    );
    std::process::Command::new("cmd.exe")
        .raw_arg(cmd)
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Whether the WinUI 2.8 framework package is installed for this user.
pub fn winui_present() -> bool {
    use windows::Win32::Storage::Packaging::Appx::GetPackagesByPackageFamily;
    let (mut count, mut len) = (0u32, 0u32);
    unsafe {
        let _ = GetPackagesByPackageFamily(
            &HSTRING::from(WINUI_FAMILY),
            &mut count,
            None,
            &mut len,
            None,
        );
    }
    count > 0
}

/// Runs `open` on the XAML thread, or, if XAML could not start (most
/// likely the WinUI 2.8 framework package is missing), says so once per
/// process instead of silently showing nothing.
pub fn unless_xaml_failed(open: fn()) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SHOWN: AtomicBool = AtomicBool::new(false);
    if !crate::ui::failed() {
        return open();
    }
    if SHOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    if message(tr(S::XamlFailed), MB_ICONWARNING | MB_YESNO) == IDYES {
        registration::shell_open(&format!("{}#requirements", crate::ui::settings::REPO));
    }
}

/// Stops a running resident so its exe can be replaced or deleted.
fn stop_resident() {
    // A test install (GRAVESNIP_INSTALL_ROOT) without its own instance name
    // would otherwise quit the user's real copy.
    if std::env::var_os("GRAVESNIP_INSTALL_ROOT").is_some()
        && std::env::var_os("GRAVESNIP_INSTANCE").is_none()
    {
        return;
    }
    if crate::instance::try_acquire().is_some() {
        return;
    }
    let _ = crate::instance::forward(&crate::instance::Forwarded {
        args: vec!["--quit".into()],
        cwd: String::new(),
        t0: 0,
    });
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if crate::instance::try_acquire().is_some() {
            return;
        }
    }
}

fn message(text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(tr(S::AppName)),
            flags,
        )
    }
}

/// Handles `--install` / `--uninstall` and the setup-named exe. Returns
/// the exit code, or None if the arguments are not ours.
pub fn from_args(args: &[String]) -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    let has = |f: &str| args.iter().any(|a| a == f);
    let first = args.first().map(String::as_str);
    let do_install = first == Some("--install") || (args.is_empty() && is_setup_name(&exe));
    let do_uninstall = first == Some("--uninstall");
    if !do_install && !do_uninstall {
        return None;
    }
    let quiet = has("--quiet");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let layout = match Layout::from_env() {
        Ok(l) => l,
        Err(e) => {
            if !quiet {
                message(&format!("{}\n\n{e}", tr(S::InstallFailed)), MB_ICONERROR);
            }
            return Some(1);
        }
    };
    let test_root = std::env::var_os("GRAVESNIP_INSTALL_ROOT").is_some();
    stop_resident();
    if do_uninstall {
        return Some(match uninstall(&layout, has("--purge"), &exe) {
            Ok(r) => {
                if !quiet {
                    message(tr(S::UninstallDone), MB_ICONINFORMATION);
                }
                // Only now: the helper gives up after ~15 s, and the exe
                // stays locked while the dialog is open.
                if r == Removal::Deferred {
                    if let Err(e) = schedule_delete(&layout.install_dir) {
                        layout.log(&format!("schedule delete: {e}"));
                    }
                }
                0
            }
            Err(e) => {
                layout.log(&format!("uninstall failed: {e}"));
                if !quiet {
                    message(&format!("{}\n\n{e}", tr(S::UninstallFailed)), MB_ICONERROR);
                }
                1
            }
        });
    }
    if let Err(e) = install(&layout, &exe) {
        layout.log(&format!("install failed: {e}"));
        if !quiet {
            message(&format!("{}\n\n{e}", tr(S::InstallFailed)), MB_ICONERROR);
        }
        return Some(1);
    }
    if !winui_present() {
        layout.log("Microsoft.UI.Xaml.2.8 framework package not found");
        if !quiet && message(tr(S::WinUiMissing), MB_ICONWARNING | MB_YESNO) == IDYES {
            registration::shell_open(&format!("{}#requirements", crate::ui::settings::REPO));
        }
    }
    if !quiet && !test_root {
        let _ = std::process::Command::new(layout.exe())
            .current_dir(&layout.install_dir)
            .spawn();
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestRoot {
        dir: PathBuf,
        key: String,
    }

    impl TestRoot {
        fn new(name: &str) -> TestRoot {
            let dir = std::env::temp_dir().join(format!(
                "gravesnip-install-ut-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TestRoot {
                dir,
                key: format!("Software\\gravesnip-test\\ut-{name}-{}", std::process::id()),
            }
        }
        fn layout(&self) -> Layout {
            let root = open_test_root(&self.key).unwrap();
            Layout::new(
                &self.dir,
                &self.dir.join("Start Menu").join("Programs"),
                root,
                true,
            )
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(self.key.as_str()));
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(self.key.as_str()));
            }
        }
    }

    fn fake_exe(t: &TestRoot) -> PathBuf {
        let p = t.dir.join("download").join("gravesnip-9.9.9-x64-setup.exe");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"MZ not really an exe").unwrap();
        p
    }

    #[test]
    fn setup_name() {
        assert!(is_setup_name(Path::new(
            r"C:\d\gravesnip-1.0.0-x64-setup.exe"
        )));
        assert!(is_setup_name(Path::new(
            r"C:\d\GRAVESNIP-1.0.0-X64-SETUP.EXE"
        )));
        assert!(!is_setup_name(Path::new(r"C:\d\gravesnip.exe")));
        assert!(!is_setup_name(Path::new(r"C:\d\setup-gravesnip.exe")));
    }

    #[test]
    fn install_then_uninstall_keeps_settings() {
        let t = TestRoot::new("keep");
        let l = t.layout();
        let src = fake_exe(&t);
        install(&l, &src).unwrap();
        assert_eq!(
            std::fs::read(l.exe()).unwrap(),
            std::fs::read(&src).unwrap()
        );
        assert!(l.install_dir.join("app.png").is_file());
        assert_eq!(
            l.install_dir.join("resources.pri").is_file(),
            !PRI.is_empty()
        );
        assert!(l.shortcut().is_file());
        let exe = l.exe().display().to_string();
        assert_eq!(
            registration::read_str(
                l.root,
                "Software\\Classes\\gravesnip.screenclip\\shell\\open\\command",
                None
            ),
            Some(format!("\"{exe}\" \"%1\""))
        );
        assert_eq!(
            registration::read_str(l.root, UNINSTALL_KEY, Some("UninstallString")),
            Some(format!("\"{exe}\" --uninstall"))
        );
        assert_eq!(
            registration::read_str(l.root, UNINSTALL_KEY, Some("Publisher")).as_deref(),
            Some("LoreanXavier")
        );
        // Default settings start at sign-in.
        assert_eq!(
            registration::read_str(
                l.root,
                "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                Some(APP_NAME)
            ),
            Some(format!("\"{exe}\" --background"))
        );
        // Reinstalling over an existing copy works.
        install(&l, &src).unwrap();

        Settings::default().save(&l.settings_path()).unwrap();
        let r = uninstall(&l, false, &src).unwrap();
        assert_eq!(r, Removal::Done);
        assert!(!l.install_dir.exists());
        assert!(!l.shortcut().exists());
        assert!(l.settings_path().is_file(), "settings must survive");
        for (path, name) in [
            (
                "Software\\Classes\\gravesnip.screenclip\\shell\\open\\command",
                None,
            ),
            (UNINSTALL_KEY, Some("DisplayName")),
            ("Software\\RegisteredApplications", Some(APP_NAME)),
            (
                "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                Some(APP_NAME),
            ),
        ] {
            assert_eq!(registration::read_str(l.root, path, name), None, "{path}");
        }
    }

    #[test]
    fn purge_removes_settings_and_start_at_login_follows_setting() {
        let t = TestRoot::new("purge");
        let l = t.layout();
        let src = fake_exe(&t);
        Settings {
            start_at_login: false,
            ..Default::default()
        }
        .save(&l.settings_path())
        .unwrap();
        install(&l, &src).unwrap();
        assert_eq!(
            registration::read_str(
                l.root,
                "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                Some(APP_NAME)
            ),
            None
        );
        uninstall(&l, true, &src).unwrap();
        assert!(!l.data_dir.exists());
        assert!(!l.install_dir.exists());
    }

    #[test]
    fn portable_marker_is_not_installed() {
        let t = TestRoot::new("portable");
        let l = t.layout();
        let src = fake_exe(&t);
        std::fs::create_dir_all(&l.install_dir).unwrap();
        std::fs::write(l.install_dir.join(PORTABLE_MARKER), "").unwrap();
        install(&l, &src).unwrap();
        assert!(!l.install_dir.join(PORTABLE_MARKER).exists());
        uninstall(&l, true, &src).unwrap();
    }

    #[test]
    fn uninstall_never_deletes_a_foreign_folder() {
        let t = TestRoot::new("foreign");
        let mut l = t.layout();
        l.install_dir = t.dir.join("Programs").join("something-else");
        std::fs::create_dir_all(&l.install_dir).unwrap();
        std::fs::write(l.install_dir.join("keep.txt"), "x").unwrap();
        uninstall(&l, false, &fake_exe(&t)).unwrap();
        assert!(l.install_dir.join("keep.txt").exists());
    }
}
