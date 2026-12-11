//! Per-user installer built into the exe. No admin rights: files go to
//! `%LOCALAPPDATA%\Programs\gravesnip`, everything else under HKCU.
//!
//! - `--install [--quiet] [--force]` stops a running gravesnip (and waits
//!   for its process to exit), stages the new files, swaps them in with a
//!   rollback list, registers the handler, adds a Start menu shortcut and
//!   an Uninstall entry, then starts the installed copy: the "set up"
//!   window, or under `--quiet` the background resident if one was
//!   running or it starts at sign-in.
//! - `--uninstall [--quiet] [--purge]` undoes all of that. Settings stay
//!   unless `--purge` is given.
//! - An exe whose name ends in `-setup` (also `-setup (1)` and the like, a
//!   browser's second download) installs itself when started without
//!   arguments.
//!
//! Exit codes: `gravesnip_core::setup::exit`.
//!
//! Tests: `GRAVESNIP_INSTALL_ROOT=<dir>` stands in for `%LOCALAPPDATA%` and
//! the Start menu, and `GRAVESNIP_REG_ROOT=<subkey of HKCU>` takes the place
//! of HKCU (default `Software\gravesnip-test` whenever the install root is
//! overridden), so nothing touches the real profile. Under a test root
//! nothing is started afterwards unless `GRAVESNIP_INSTANCE` and
//! `GRAVESNIP_TEST_RESTART` are both set, and `GRAVESNIP_TEST_FAIL_AT`
//! makes one step fail to exercise the rollback.

use crate::registration::{self, APP_NAME};
use crate::strings::{tr, S};
use gravesnip_core::settings::{Settings, PORTABLE_MARKER};
use gravesnip_core::setup::{self, exit, After};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const EXE_NAME: &str = "gravesnip.exe";
pub const PRI_NAME: &str = "resources.pri";
pub const ICON_NAME: &str = "app.png";
/// Every file setup puts into the install folder.
pub const FILES: [&str; 3] = [EXE_NAME, PRI_NAME, ICON_NAME];
pub const UNINSTALL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\gravesnip";
const PUBLISHER: &str = "LoreanXavier";
const WINUI_FAMILY: &str = "Microsoft.UI.Xaml.2.8_8wekyb3d8bbwe";
const STAGE_DIR: &str = ".new";
/// How long setup waits for a running gravesnip to exit.
const QUIT_TIMEOUT_MS: u32 = 15_000;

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

/// Whether this process runs under a test install root.
pub fn test_root() -> bool {
    std::env::var_os("GRAVESNIP_INSTALL_ROOT").is_some()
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

/// The release download is named `gravesnip-<ver>-x64-setup.exe`; a second
/// download of it may be `... -setup (1).exe`.
pub fn is_setup_name(exe: &Path) -> bool {
    exe.file_stem()
        .is_some_and(|s| setup::is_setup_stem(&s.to_string_lossy()))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x
            .to_string_lossy()
            .eq_ignore_ascii_case(&y.to_string_lossy()),
        _ => false,
    }
}

/// Removes the Mark of the Web a downloaded setup would pass on to the
/// installed files (CopyFileEx copies alternate data streams).
fn strip_zone(p: &Path) {
    let mut s = p.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    let _ = std::fs::remove_file(PathBuf::from(s));
}

fn has_zone(p: &Path) -> bool {
    let mut s = p.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    PathBuf::from(s).exists()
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

/// The target is set as an ID list, not with SetPath: SetPath expands
/// `%NAME%` in the path, so a folder like `C:\Users\a%PATH%b` became a
/// different (or too long) path. No icon location either, for the same
/// reason: a shortcut shows its target's first icon by default.
fn create_shortcut(lnk: &Path, target: &Path) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let pidl = ILCreateFromPathW(&HSTRING::from(target.as_os_str()));
        if pidl.is_null() {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        let r = link.SetIDList(pidl);
        ILFree(Some(pidl));
        r?;
        if let Some(d) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(d.as_os_str()))?;
        }
        link.SetDescription(&HSTRING::from("Screen capture and screen recording"))?;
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

/// The version an existing installation reports in Installed apps.
pub fn installed_version(l: &Layout) -> Option<String> {
    registration::read_str(l.root, UNINSTALL_KEY, Some("DisplayVersion"))
}

/// Why `install` stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum InstallError {
    /// A newer version is installed and `force` was not given.
    Downgrade { installed: String },
    /// Something failed; every file is as it was before (rolled back).
    Failed(String),
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallError::Downgrade { installed } => write!(
                f,
                "{installed} is installed, this setup is {}",
                env!("CARGO_PKG_VERSION")
            ),
            InstallError::Failed(e) => f.write_str(e),
        }
    }
}

/// Where a file comes from.
enum Source<'a> {
    File(&'a Path),
    Bytes(&'static [u8]),
}

/// One file put in place, for the rollback: `aside` holds the old copy
/// (None if there was none).
struct Swapped {
    dst: PathBuf,
    aside: Option<PathBuf>,
}

/// Files swapped in so far. Dropped without `commit`, it puts the old
/// files back.
struct Journal {
    done: Vec<Swapped>,
    committed: bool,
}

impl Journal {
    fn rollback(&mut self) {
        while let Some(s) = self.done.pop() {
            match &s.aside {
                Some(a) => {
                    // The new file goes aside too if it cannot be deleted.
                    if s.dst.exists() && std::fs::remove_file(&s.dst).is_err() {
                        let _ = std::fs::rename(&s.dst, free_aside(&s.dst));
                    }
                    let _ = std::fs::rename(a, &s.dst);
                }
                None => {
                    let _ = std::fs::remove_file(&s.dst);
                }
            }
        }
    }

    /// Keeps the new files; the old ones are deleted (or left as `.old<n>`
    /// if still in use, for the next run to clean up).
    fn commit(mut self) {
        self.committed = true;
        for s in &self.done {
            if let Some(a) = &s.aside {
                let _ = std::fs::remove_file(a);
            }
        }
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        if !self.committed {
            self.rollback();
        }
    }
}

/// An unused `<file>.old<n>` next to `dst`. Never an existing name: during a
/// rollback that could be the old copy being restored.
fn free_aside(dst: &Path) -> PathBuf {
    let dir = dst.parent().unwrap_or(Path::new("."));
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    (0..1000)
        .map(|i| dir.join(setup::aside_name(&name, i)))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(setup::aside_name(&name, 1000)))
}

/// `<name>.del<n>`: where `uninstall` parks an entry before deleting it.
fn free_uninstall_aside(p: &Path) -> PathBuf {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    (0..1000)
        .map(|i| p.with_file_name(format!("{name}.del{i}")))
        .find(|a| !a.exists())
        .unwrap_or_else(|| p.with_file_name(format!("{name}.del1000")))
}

/// Deletes `.old<n>` files and a stale staging folder left by an earlier
/// update. Files still in use stay for the next time.
pub fn clean_leftovers(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join(STAGE_DIR));
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if setup::is_aside_of(&n, &FILES) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn same_content(path: &Path, src: &Source) -> bool {
    let Ok(m) = std::fs::metadata(path) else {
        return false;
    };
    match src {
        Source::Bytes(b) => m.len() == b.len() as u64 && std::fs::read(path).is_ok_and(|d| d == *b),
        Source::File(f) => {
            std::fs::metadata(f).is_ok_and(|fm| fm.len() == m.len())
                && match (std::fs::read(path), std::fs::read(f)) {
                    (Ok(a), Ok(b)) => a == b,
                    _ => false,
                }
        }
    }
}

/// A test hook: `GRAVESNIP_TEST_FAIL_AT=<step>` under a test root makes
/// that step fail. Steps: `stage`, `swap:<file>`, `register`, `shortcut`,
/// `uninstall-entry`.
fn check_fail(fail_at: Option<&str>, step: &str) -> Result<(), String> {
    if fail_at.is_some_and(|f| f.eq_ignore_ascii_case(step)) {
        Err(format!(
            "{step}: failed on purpose (GRAVESNIP_TEST_FAIL_AT)"
        ))
    } else {
        Ok(())
    }
}

/// Installs `src` into `l`. Does not start or stop anything.
pub fn install(l: &Layout, src: &Path, force: bool) -> Result<Vec<&'static str>, InstallError> {
    let fail_at = if test_root() {
        std::env::var("GRAVESNIP_TEST_FAIL_AT").ok()
    } else {
        None
    };
    install_with(l, src, force, fail_at.as_deref())
}

/// `install`, with a step to fail on purpose. Returns the files that were
/// replaced (identical files are left alone).
pub fn install_with(
    l: &Layout,
    src: &Path,
    force: bool,
    fail_at: Option<&str>,
) -> Result<Vec<&'static str>, InstallError> {
    if let Some(v) = installed_version(l) {
        if !force && gravesnip_core::update::is_newer(&v, env!("CARGO_PKG_VERSION")) {
            return Err(InstallError::Downgrade { installed: v });
        }
    }
    let failed = InstallError::Failed;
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
        .map_err(|e| failed(format!("create {}: {e}", l.install_dir.display())))?;
    clean_leftovers(&l.install_dir);

    let mut payload: Vec<(&'static str, Source)> = Vec::new();
    if same_file(src, &target) {
        l.log("running from the install folder; the exe is left as it is");
    } else {
        payload.push((EXE_NAME, Source::File(src)));
    }
    if PRI.is_empty() {
        l.log("this build carries no resources.pri (makepri was missing)");
    } else {
        payload.push((PRI_NAME, Source::Bytes(PRI)));
    }
    payload.push((ICON_NAME, Source::Bytes(ICON_PNG)));
    // Unchanged files stay: nothing to replace, nothing to fail on.
    payload.retain(|(name, s)| !same_content(&l.install_dir.join(name), s));

    // 1. Stage every new file next to the install, without Mark of the Web.
    let stage = l.install_dir.join(STAGE_DIR);
    let staged: Vec<(&'static str, PathBuf)> = (|| {
        check_fail(fail_at, "stage")?;
        if payload.is_empty() {
            return Ok(Vec::new());
        }
        std::fs::create_dir_all(&stage).map_err(|e| format!("create {}: {e}", stage.display()))?;
        let mut out = Vec::new();
        for (name, s) in &payload {
            let p = stage.join(name);
            match s {
                Source::File(f) => std::fs::copy(f, &p).map(|_| ()),
                Source::Bytes(b) => std::fs::write(&p, b),
            }
            .map_err(|e| format!("stage {name}: {e}"))?;
            strip_zone(&p);
            out.push((*name, p));
        }
        Ok(out)
    })()
    .map_err(|e: String| {
        let _ = std::fs::remove_dir_all(&stage);
        failed(e)
    })?;

    // 2. Swap them in. A running or mapped file can be renamed but not
    //    overwritten, so the old one moves aside first. Any error puts
    //    every old file back (Journal's Drop).
    let mut journal = Journal {
        done: Vec::new(),
        committed: false,
    };
    let before: std::cell::RefCell<Option<(registration::Snapshot, Option<Vec<u8>>)>> =
        std::cell::RefCell::new(None);
    let result = (|| -> Result<(), String> {
        for (name, p) in &staged {
            let dst = l.install_dir.join(name);
            let aside = if dst.exists() {
                let a = free_aside(&dst);
                std::fs::rename(&dst, &a).map_err(|e| format!("move old {name} aside: {e}"))?;
                Some(a)
            } else {
                None
            };
            let moved = check_fail(fail_at, &format!("swap:{name}")).and_then(|_| {
                std::fs::rename(p, &dst).map_err(|e| format!("put {name} in place: {e}"))
            });
            journal.done.push(Swapped {
                dst: dst.clone(),
                aside,
            });
            moved?;
        }
        for f in FILES {
            // Also for files an older setup copied with the mark.
            let p = l.install_dir.join(f);
            if has_zone(&p) {
                strip_zone(&p);
            }
        }
        // An installed copy is never portable.
        let _ = std::fs::remove_file(l.install_dir.join(PORTABLE_MARKER));

        // From here on the registry and the Start menu change too: keep
        // what was there, to put it back exactly if a later step fails.
        // (Not "unregister": a dev copy's registration, or a legacy alias
        // the user's default names, may have been there before.)
        let (trees, values) = registration::handler_scope();
        let mut trees = trees;
        trees.push(UNINSTALL_KEY.to_string());
        *before.borrow_mut() = Some((
            registration::Snapshot::take(l.root, &trees, &values),
            std::fs::read(l.shortcut()).ok(),
        ));
        check_fail(fail_at, "register")?;
        registration::register_at(l.root, &target).map_err(|e| format!("register: {e}"))?;
        let settings = Settings::load(&l.settings_path());
        registration::set_start_at_login_at(
            l.root,
            &target.display().to_string(),
            settings.start_at_login,
        );
        check_fail(fail_at, "shortcut")?;
        create_shortcut(&l.shortcut(), &target).map_err(|e| format!("shortcut: {e}"))?;
        check_fail(fail_at, "uninstall-entry")?;
        write_uninstall_key(l).map_err(|e| format!("uninstall entry: {e}"))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&stage);
    match result {
        Ok(()) => {
            let replaced: Vec<&'static str> = staged.iter().map(|(n, _)| *n).collect();
            journal.commit();
            l.log(&format!(
                "installed {} to {} (replaced: {})",
                env!("CARGO_PKG_VERSION"),
                target.display(),
                if replaced.is_empty() {
                    "nothing".to_string()
                } else {
                    replaced.join(", ")
                }
            ));
            Ok(replaced)
        }
        Err(e) => {
            if let Some((reg, lnk)) = before.borrow_mut().take() {
                reg.restore(l.root);
                match lnk {
                    Some(bytes) => {
                        let _ = std::fs::write(l.shortcut(), bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(l.shortcut());
                    }
                }
            }
            journal.rollback();
            journal.committed = true;
            l.log(&format!(
                "install failed, previous files, registry and shortcut restored: {e}"
            ));
            Err(failed(e))
        }
    }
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
///
/// Files go first: if one is in use, nothing in the registry or Installed
/// apps is touched and the exe stays, so the user can close what holds
/// the file and uninstall again.
pub fn uninstall(l: &Layout, purge: bool, running: &Path) -> Result<Removal, String> {
    let dir = &l.install_dir;
    // Only ever delete the folder we install to, and only if it is ours.
    let ours = dir.file_name().is_some_and(|n| n == APP_NAME) && dir.exists();
    let mut removal = Removal::Done;
    if ours {
        let inside = running
            .canonicalize()
            .ok()
            .zip(dir.canonicalize().ok())
            .is_some_and(|(r, d)| r.starts_with(d));
        let entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        // 1. Every entry is renamed aside first. A file held open without
        //    delete sharing cannot be renamed either, so if one fails, all
        //    of them go back and nothing is lost (the copy that is
        //    restarted afterwards still finds resources.pri and app.png).
        let mut aside: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut stuck = Vec::new();
        for p in entries {
            if inside && same_file(&p, running) {
                continue;
            }
            let a = free_uninstall_aside(&p);
            match std::fs::rename(&p, &a) {
                Ok(()) => aside.push((p, a)),
                Err(e) => {
                    stuck.push(format!(
                        "{}: {e}",
                        p.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    break;
                }
            }
        }
        if !stuck.is_empty() {
            for (p, a) in aside.iter().rev() {
                let _ = std::fs::rename(a, p);
            }
            return Err(format!("in use: {}", stuck.join("; ")));
        }
        // 2. Then deleted. What still cannot go (a mapped image) goes with
        //    the folder, after we exit.
        for (_, a) in &aside {
            let r = if a.is_dir() {
                std::fs::remove_dir_all(a)
            } else {
                std::fs::remove_file(a)
            };
            if r.is_err() {
                removal = Removal::Deferred;
            }
        }
        if inside || removal == Removal::Deferred {
            removal = Removal::Deferred;
        } else if let Err(e) = std::fs::remove_dir(dir) {
            // Empty now; a handle on the folder itself (Explorer) only
            // delays it.
            l.log(&format!("folder delete deferred: {e}"));
            removal = Removal::Deferred;
        }
    }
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
    Ok(removal)
}

/// The command line of the folder-delete helper. The folder itself is in
/// the environment (`GRAVESNIP_DELETE_DIR`), read with delayed expansion:
/// cmd never parses the path, so `%`, `!`, `&` or `%i` in it are harmless.
pub fn delete_helper_cmd() -> &'static str {
    "/d /v:on /c for /l %i in (1,1,15) do (ping -n 2 127.0.0.1 >nul & rmdir /s /q \"!GRAVESNIP_DELETE_DIR!\" 2>nul & if not exist \"!GRAVESNIP_DELETE_DIR!\" exit /b 0)"
}

/// A running exe cannot delete itself, and MoveFileEx's delete-on-reboot
/// needs admin rights. A hidden cmd waits a few seconds (ping) for us to
/// exit, then removes the folder.
pub fn schedule_delete(dir: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd.exe")
        .raw_arg(delete_helper_cmd())
        .env("GRAVESNIP_DELETE_DIR", dir)
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Whether the WinUI 2.8 framework package is installed for this user.
/// `GRAVESNIP_TEST_WINUI_FAMILY` names another family (tests: a missing one).
pub fn winui_present() -> bool {
    use windows::Win32::Storage::Packaging::Appx::GetPackagesByPackageFamily;
    let family =
        std::env::var("GRAVESNIP_TEST_WINUI_FAMILY").unwrap_or_else(|_| WINUI_FAMILY.into());
    let (mut count, mut len) = (0u32, 0u32);
    unsafe {
        let _ =
            GetPackagesByPackageFamily(&HSTRING::from(family), &mut count, None, &mut len, None);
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

/// Stops a running resident so its files can be replaced or deleted.
/// Returns whether one was running. Asks again (interactive) or gives up
/// (quiet) while it is recording or has unsaved work.
fn stop_resident(l: &Layout, quiet: bool) -> Result<bool, i32> {
    // A test install (GRAVESNIP_INSTALL_ROOT) without its own instance name
    // would otherwise quit the user's real copy.
    if test_root() && std::env::var_os("GRAVESNIP_INSTANCE").is_none() {
        return Ok(false);
    }
    let mut waited = false;
    loop {
        match crate::instance::quit_resident(QUIT_TIMEOUT_MS) {
            crate::instance::Quit::NotRunning => {
                // A copy from the install folder that is still starting
                // (it has not taken the resident mutex yet) would keep
                // running from a renamed exe: wait for it, then quit it.
                if !waited && !copies_in(&l.install_dir).is_empty() {
                    waited = true;
                    l.log("a gravesnip from the install folder is starting; waiting for it");
                    if wait_for_starting_copy(&l.install_dir, STARTING_COPY_MS) {
                        continue;
                    }
                }
                return Ok(false);
            }
            crate::instance::Quit::Exited => return Ok(true),
            crate::instance::Quit::TimedOut => {
                // Go on: the swap renames the old files, and rolls back if
                // that fails.
                l.log("the running gravesnip did not exit in time");
                return Ok(true);
            }
            crate::instance::Quit::Busy => {
                l.log("the running gravesnip is busy (recording or unsaved work)");
                if quiet || message(tr(S::SetupBusy), MB_ICONWARNING | MB_RETRYCANCEL) != IDRETRY {
                    return Err(exit::BUSY);
                }
            }
        }
    }
}

/// How long setup waits for a gravesnip it finds starting (or started
/// itself) to take the resident mutex.
const STARTING_COPY_MS: u64 = 10_000;

/// Processes in this session (other than us) whose exe is in `dir`:
/// `gravesnip.exe`, or one of its `.old<n>` copies.
fn copies_in(dir: &Path) -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::*;
    let Ok(dir) = dir.canonicalize() else {
        return Vec::new();
    };
    let me = std::process::id();
    let mut session = 0u32;
    let mut pids = vec![0u32; 4096];
    let mut bytes = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(me, &mut session);
        if EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut bytes).is_err() {
            return Vec::new();
        }
    }
    pids.truncate(bytes as usize / 4);
    pids.into_iter()
        .filter(|&pid| {
            if pid == me || pid == 0 {
                return false;
            }
            let mut s = 0u32;
            if unsafe { ProcessIdToSessionId(pid, &mut s) }.is_err() || s != session {
                return false;
            }
            let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
            else {
                return false;
            };
            let mut buf = vec![0u16; 32768];
            let mut n = buf.len() as u32;
            let ok = unsafe {
                QueryFullProcessImageNameW(
                    h,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(buf.as_mut_ptr()),
                    &mut n,
                )
            }
            .is_ok();
            unsafe {
                let _ = CloseHandle(h);
            }
            if !ok {
                return false;
            }
            let img = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]));
            let name = img
                .file_name()
                .map(|f| f.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            (name == EXE_NAME || setup::is_aside_of(&name, &[EXE_NAME]))
                && img
                    .parent()
                    .and_then(|p| p.canonicalize().ok())
                    .is_some_and(|p| {
                        p.to_string_lossy()
                            .eq_ignore_ascii_case(&dir.to_string_lossy())
                    })
        })
        .collect()
}

/// Waits until a resident holds the mutex (true), or no copy from `dir`
/// is left (false), for at most `ms`. Only ever waits, never kills.
fn wait_for_starting_copy(dir: &Path, ms: u64) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        if crate::instance::resident_running() {
            return true;
        }
        if copies_in(dir).is_empty() || std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Starts `exe` with `arg` (no window of ours unless the arg opens one).
/// Under a test root only with an instance name and GRAVESNIP_TEST_RESTART.
///
/// Returns once the new copy holds the resident mutex (or has exited, or
/// after `STARTING_COPY_MS`), while this setup still holds the setup lock:
/// a second setup started right behind this one then finds a running
/// resident to stop, instead of one that is still starting.
fn start_installed(l: &Layout, exe: &Path, args: &[&str]) {
    if test_root()
        && (std::env::var_os("GRAVESNIP_INSTANCE").is_none()
            || std::env::var_os("GRAVESNIP_TEST_RESTART").is_none())
    {
        return;
    }
    let mut child = match std::process::Command::new(exe)
        .args(args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .spawn()
    {
        Ok(c) => {
            l.log(&format!(
                "started {} {} (pid {})",
                exe.display(),
                args.join(" "),
                c.id()
            ));
            c
        }
        Err(e) => {
            l.log(&format!("could not start {}: {e}", exe.display()));
            return;
        }
    };
    let t = std::time::Instant::now();
    let end = t + std::time::Duration::from_millis(STARTING_COPY_MS);
    loop {
        if crate::instance::resident_running() {
            l.log(&format!(
                "the new copy is resident after {} ms",
                t.elapsed().as_millis()
            ));
            return;
        }
        if let Ok(Some(st)) = child.try_wait() {
            l.log(&format!("the new copy exited ({st})"));
            return;
        }
        if std::time::Instant::now() >= end {
            l.log("the new copy is not resident yet; not waiting longer");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A message box. Under a test root none is shown (it would wait for a
/// click nobody makes) unless GRAVESNIP_TEST_DIALOGS is set; the answer
/// is then "no" / "cancel".
fn message(text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    if test_root() && std::env::var_os("GRAVESNIP_TEST_DIALOGS").is_none() {
        return IDCANCEL;
    }
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(tr(S::AppName)),
            flags,
        )
    }
}

/// One setup at a time (per instance name, so tests do not wait on a
/// real setup). Held until the process exits.
fn setup_lock() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::Foundation::*;
    use windows::Win32::System::Threading::*;
    let name = crate::instance::setup_mutex_name();
    unsafe {
        let h = CreateMutexW(None, false, &name).ok()?;
        match WaitForSingleObject(h, 60_000) {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Some(h),
            _ => {
                let _ = CloseHandle(h);
                None
            }
        }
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
            return Some(exit::FAILED);
        }
    };
    let Some(_lock) = setup_lock() else {
        layout.log("another setup is running");
        if !quiet {
            message(tr(S::SetupRunning), MB_ICONWARNING);
        }
        return Some(exit::SETUP_RUNNING);
    };
    if do_uninstall {
        return Some(run_uninstall(&layout, &exe, quiet, has("--purge")));
    }
    Some(run_install(&layout, &exe, quiet, has("--force")))
}

fn run_uninstall(layout: &Layout, exe: &Path, quiet: bool, purge: bool) -> i32 {
    let was_running = match stop_resident(layout, quiet) {
        Ok(r) => r,
        Err(code) => return code,
    };
    match uninstall(layout, purge, exe) {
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
            exit::OK
        }
        Err(e) => {
            layout.log(&format!("uninstall failed, nothing removed: {e}"));
            if was_running {
                start_installed(layout, &layout.exe(), &["--background"]);
            }
            if !quiet {
                message(&format!("{}\n\n{e}", tr(S::UninstallFailed)), MB_ICONERROR);
            }
            exit::FAILED
        }
    }
}

fn run_install(layout: &Layout, exe: &Path, quiet: bool, force: bool) -> i32 {
    // Checked before the resident is stopped, so a refused downgrade
    // leaves everything running.
    if let Some(v) = installed_version(layout) {
        if !force && gravesnip_core::update::is_newer(&v, env!("CARGO_PKG_VERSION")) {
            layout.log(&format!(
                "refused: {v} is installed, this setup is {}",
                env!("CARGO_PKG_VERSION")
            ));
            if !quiet {
                message(
                    &tr(S::SetupDowngrade)
                        .replace("{installed}", &v)
                        .replace("{this}", env!("CARGO_PKG_VERSION")),
                    MB_ICONWARNING,
                );
            }
            return exit::DOWNGRADE;
        }
    }
    let updated = installed_version(layout).is_some();
    let was_running = match stop_resident(layout, quiet) {
        Ok(r) => r,
        Err(code) => return code,
    };
    if let Err(e) = install(layout, exe, force) {
        layout.log(&format!("install failed: {e}"));
        // The previous files are back: bring back what was running.
        if was_running && layout.exe().is_file() {
            start_installed(layout, &layout.exe(), &["--background"]);
        }
        if !quiet {
            message(&format!("{}\n\n{e}", tr(S::InstallFailed)), MB_ICONERROR);
        }
        return match e {
            InstallError::Downgrade { .. } => exit::DOWNGRADE,
            InstallError::Failed(_) => exit::FAILED,
        };
    }
    if !winui_present() {
        layout.log("Microsoft.UI.Xaml.2.8 framework package not found");
        if !quiet && message(tr(S::WinUiMissing), MB_ICONWARNING | MB_YESNO) == IDYES {
            registration::shell_open(&format!("{}#requirements", crate::ui::settings::REPO));
        }
    }
    let settings = Settings::load(&layout.settings_path());
    let after = setup::after_install(quiet, was_running, settings.start_at_login);
    if let Some(arg) = after.arg() {
        let mut args = vec![arg];
        if after == After::SetupDone && updated {
            args.push("--updated");
        }
        start_installed(layout, &layout.exe(), &args);
    }
    if after == After::Nothing {
        layout.log("nothing started (quiet, no resident before, no start at sign-in)");
    }
    exit::OK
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

    fn fake_exe(t: &TestRoot, body: &[u8]) -> PathBuf {
        let p = t.dir.join("download").join("gravesnip-9.9.9-x64-setup.exe");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
        p
    }

    /// Every value under the test key, as `path\name=data` lines.
    fn dump(l: &Layout, path: &str) -> Vec<String> {
        let mut out = Vec::new();
        registration::walk(l.root, path, &mut |p, n, v| {
            out.push(format!("{p}\\{n}={v}"))
        });
        out.sort();
        out
    }

    #[test]
    fn setup_name() {
        assert!(is_setup_name(Path::new(
            r"C:\d\gravesnip-1.0.0-x64-setup.exe"
        )));
        assert!(is_setup_name(Path::new(
            r"C:\d\GRAVESNIP-1.0.0-X64-SETUP.EXE"
        )));
        assert!(is_setup_name(Path::new(
            r"C:\d\gravesnip-1.0.0-x64-setup (1).exe"
        )));
        assert!(!is_setup_name(Path::new(r"C:\d\gravesnip.exe")));
        assert!(!is_setup_name(Path::new(r"C:\d\setup-gravesnip.exe")));
    }

    #[test]
    fn install_then_uninstall_keeps_settings() {
        let t = TestRoot::new("keep");
        let l = t.layout();
        let src = fake_exe(&t, b"MZ not really an exe");
        install(&l, &src, false).unwrap();
        assert_eq!(
            std::fs::read(l.exe()).unwrap(),
            std::fs::read(&src).unwrap()
        );
        assert!(l.install_dir.join("app.png").is_file());
        assert_eq!(
            l.install_dir.join("resources.pri").is_file(),
            !PRI.is_empty()
        );
        assert!(!l.install_dir.join(STAGE_DIR).exists());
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
        // Reinstalling the same files replaces nothing.
        assert_eq!(install(&l, &src, false).unwrap(), Vec::<&str>::new());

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
    fn update_keeps_registry_identical_and_leaves_no_old_files() {
        let t = TestRoot::new("update");
        let l = t.layout();
        let v1 = fake_exe(&t, b"MZ version one");
        install(&l, &v1, false).unwrap();
        let before = dump(&l, "Software");
        // A stray .old file from an earlier update gets cleaned up too.
        std::fs::write(l.install_dir.join("gravesnip.exe.old3"), b"x").unwrap();
        let v2 = fake_exe(&t, b"MZ version two, longer");
        assert_eq!(install(&l, &v2, false).unwrap(), vec![EXE_NAME]);
        assert_eq!(std::fs::read(l.exe()).unwrap(), b"MZ version two, longer");
        let after = dump(&l, "Software");
        // Same ProgIDs, same paths, same command strings: only the size
        // estimate may differ.
        let strip = |v: &[String]| -> Vec<String> {
            v.iter()
                .filter(|l| !l.contains("EstimatedSize"))
                .cloned()
                .collect()
        };
        assert_eq!(strip(&before), strip(&after));
        let left: Vec<String> = std::fs::read_dir(&l.install_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(left.iter().all(|n| FILES.contains(&n.as_str())), "{left:?}");
    }

    #[test]
    fn a_failed_update_puts_the_old_files_back() {
        let t = TestRoot::new("rollback");
        let l = t.layout();
        let v1 = fake_exe(&t, b"MZ version one");
        install(&l, &v1, false).unwrap();
        let reg_before = dump(&l, "Software");
        let v2 = fake_exe(&t, b"MZ version two");
        // A corrupt pri and icon on disk, so all three files are replaced.
        std::fs::write(l.install_dir.join(PRI_NAME), b"old pri").unwrap();
        std::fs::write(l.install_dir.join(ICON_NAME), b"old png").unwrap();
        for step in [
            "stage",
            "swap:gravesnip.exe",
            "swap:app.png",
            "register",
            "shortcut",
            "uninstall-entry",
        ] {
            let e = install_with(&l, &v2, false, Some(step)).unwrap_err();
            assert!(matches!(e, InstallError::Failed(_)), "{step}");
            assert_eq!(std::fs::read(l.exe()).unwrap(), b"MZ version one", "{step}");
            assert_eq!(
                std::fs::read(l.install_dir.join(ICON_NAME)).unwrap(),
                b"old png",
                "{step}"
            );
            if !PRI.is_empty() {
                assert_eq!(
                    std::fs::read(l.install_dir.join(PRI_NAME)).unwrap(),
                    b"old pri",
                    "{step}"
                );
            }
            assert!(!l.install_dir.join(STAGE_DIR).exists(), "{step}");
            assert!(
                std::fs::read_dir(&l.install_dir)
                    .unwrap()
                    .flatten()
                    .all(|e| !e.file_name().to_string_lossy().contains(".old")),
                "{step}"
            );
            // Registration still points at the same, existing exe, and
            // every key and value is as it was.
            assert!(!registration::own_registration_is_dangling_at(l.root));
            assert_eq!(dump(&l, "Software"), reg_before, "{step}");
            assert!(l.shortcut().is_file(), "{step}");
        }
        install_with(&l, &v2, false, None).unwrap();
        assert_eq!(std::fs::read(l.exe()).unwrap(), b"MZ version two");
    }

    /// A fresh install that fails after it started writing the registry
    /// puts every key back as it was, including a dev copy's registration
    /// and the legacy alias the user's default names (both must survive:
    /// the user's Win+Shift+S goes through them).
    #[test]
    fn a_failed_fresh_install_leaves_the_registry_as_it_was() {
        let t = TestRoot::new("failfresh");
        let l = t.layout();
        let dev = t.dir.join("dev").join(EXE_NAME);
        std::fs::create_dir_all(dev.parent().unwrap()).unwrap();
        std::fs::write(&dev, b"MZ dev").unwrap();
        registration::register_at(l.root, &dev).unwrap();
        registration::set_start_at_login_at(l.root, &dev.display().to_string(), true);
        let alias = "snip-rs.screenclip";
        registration::progid(
            l.root,
            alias,
            "URL:ms-screenclip (gravesnip)",
            &dev.display().to_string(),
            true,
        )
        .unwrap();
        // A stand-in for the user's choice, inside the test key (read only).
        let latest = "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\ms-screenclip\\UserChoiceLatest\\ProgId";
        registration::set_str(l.root, latest, Some("ProgId"), alias).unwrap();
        let before = dump(&l, "Software");
        let src = fake_exe(&t, b"MZ setup");
        for step in ["register", "shortcut", "uninstall-entry"] {
            let e = install_with(&l, &src, false, Some(step)).unwrap_err();
            assert!(matches!(e, InstallError::Failed(_)), "{step}");
            assert_eq!(dump(&l, "Software"), before, "{step}");
            assert!(!l.shortcut().exists(), "{step}");
            assert!(!l.exe().exists(), "{step}");
        }
        // Without the hook the same install works and repoints the alias.
        install_with(&l, &src, false, None).unwrap();
        let open = format!("\"{}\" \"%1\"", l.exe().display());
        assert_eq!(
            registration::read_str(
                l.root,
                &format!("Software\\Classes\\{alias}\\shell\\open\\command"),
                None
            ),
            Some(open)
        );
        assert_eq!(
            registration::read_str(l.root, latest, Some("ProgId")).as_deref(),
            Some(alias)
        );
    }

    /// The target of a Start menu shortcut, read back from the file.
    fn shortcut_target(lnk: &Path) -> (String, String) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Load(
                    &HSTRING::from(lnk.as_os_str()),
                    windows::Win32::System::Com::STGM(0),
                )
                .unwrap();
            let mut buf = [0u16; 1024];
            link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .unwrap();
            let n = buf.iter().position(|c| *c == 0).unwrap();
            let path = String::from_utf16_lossy(&buf[..n]);
            let mut wd = [0u16; 1024];
            link.GetWorkingDirectory(&mut wd).unwrap();
            let n = wd.iter().position(|c| *c == 0).unwrap();
            (path, String::from_utf16_lossy(&wd[..n]))
        }
    }

    /// `%NAME%` in the install path is part of the name, never expanded
    /// (it used to make the install fail, or point the shortcut elsewhere).
    #[test]
    fn a_percent_variable_in_the_install_path_is_kept_literally() {
        let t = TestRoot::new("pct");
        let root = open_test_root(&t.key).unwrap();
        let local = t.dir.join("a %PATH% b %USERNAME%");
        let l = Layout::new(&local, &local.join("Start Menu"), root, true);
        let src = fake_exe(&t, b"MZ pct");
        install(&l, &src, false).unwrap();
        let (target, wd) = shortcut_target(&l.shortcut());
        // Compare canonical paths: %TEMP% can be an 8.3 short path (CI
        // runners use C:\Users\RUNNER~1), while the shortcut keeps the long
        // one. Both still contain the literal %PATH% and %USERNAME%.
        let same = |a: &str, b: &std::path::Path| {
            std::fs::canonicalize(a).ok() == std::fs::canonicalize(b).ok()
        };
        assert!(
            target.contains("%PATH%") && target.contains("%USERNAME%"),
            "{target}"
        );
        assert!(same(&target, &l.exe()), "{target}");
        assert!(same(&wd, &l.install_dir), "{wd}");
        uninstall(&l, false, &src).unwrap();
        assert!(!l.install_dir.exists());
    }

    #[test]
    fn a_running_exe_is_replaced_by_rename() {
        let t = TestRoot::new("locked");
        let l = t.layout();
        install(&l, &fake_exe(&t, b"MZ one"), false).unwrap();
        // Held open without write sharing, as a running image is: it can
        // be renamed (FILE_SHARE_DELETE) but not overwritten.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x4) // READ | DELETE
            .open(l.exe())
            .unwrap();
        assert!(std::fs::write(l.exe(), b"x").is_err());
        install(&l, &fake_exe(&t, b"MZ two"), false).unwrap();
        assert_eq!(std::fs::read(l.exe()).unwrap(), b"MZ two");
        drop(held);
        // The old copy was still open at commit time: it stays as .old0
        // and goes at the next install.
        install(&l, &fake_exe(&t, b"MZ two"), false).unwrap();
        assert!(std::fs::read_dir(&l.install_dir)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains(".old")));
    }

    #[test]
    fn mark_of_the_web_is_not_installed() {
        let t = TestRoot::new("motw");
        let l = t.layout();
        let src = fake_exe(&t, b"MZ downloaded");
        let mut zone = src.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        std::fs::write(PathBuf::from(&zone), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(has_zone(&src));
        install(&l, &src, false).unwrap();
        for f in FILES {
            let p = l.install_dir.join(f);
            if p.exists() {
                assert!(!has_zone(&p), "{f}");
            }
        }
        // An older install that carried the mark loses it on reinstall.
        let mut z = l.exe().into_os_string();
        z.push(":Zone.Identifier");
        std::fs::write(PathBuf::from(&z), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        install(&l, &src, false).unwrap();
        assert!(!has_zone(&l.exe()));
    }

    #[test]
    fn downgrade_is_refused_unless_forced() {
        let t = TestRoot::new("downgrade");
        let l = t.layout();
        let src = fake_exe(&t, b"MZ");
        install(&l, &src, false).unwrap();
        registration::set_str(l.root, UNINSTALL_KEY, Some("DisplayVersion"), "999.0.0").unwrap();
        assert_eq!(
            install(&l, &src, false),
            Err(InstallError::Downgrade {
                installed: "999.0.0".into()
            })
        );
        install(&l, &src, true).unwrap();
        assert_eq!(
            installed_version(&l).as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn uninstall_with_a_file_in_use_removes_nothing_from_the_registry() {
        let t = TestRoot::new("inuse");
        let l = t.layout();
        let src = fake_exe(&t, b"MZ");
        install(&l, &src, false).unwrap();
        let extra = l.install_dir.join("held.txt");
        std::fs::write(&extra, b"x").unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        // Read sharing only, as an editor holding the file would.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1)
            .open(&extra)
            .unwrap();
        let files_before: Vec<(String, Vec<u8>)> = std::fs::read_dir(&l.install_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| {
                (
                    e.file_name().to_string_lossy().to_string(),
                    std::fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        let e = uninstall(&l, false, &src).unwrap_err();
        assert!(e.contains("held.txt"), "{e}");
        // Every file is still there, unchanged (resources.pri and app.png
        // too: a copy restarted after the failure needs them).
        for (name, bytes) in &files_before {
            assert_eq!(
                std::fs::read(l.install_dir.join(name)).ok().as_ref(),
                Some(bytes),
                "{name}"
            );
        }
        assert!(std::fs::read_dir(&l.install_dir)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains(".del")));
        assert!(
            l.exe().is_file(),
            "the exe stays so uninstall can run again"
        );
        assert!(registration::read_str(l.root, UNINSTALL_KEY, Some("DisplayName")).is_some());
        assert!(!registration::own_registration_is_dangling_at(l.root));
        drop(held);
        assert_eq!(uninstall(&l, false, &src).unwrap(), Removal::Done);
        assert!(!l.install_dir.exists());
        assert!(registration::read_str(l.root, UNINSTALL_KEY, Some("DisplayName")).is_none());
    }

    #[test]
    fn purge_removes_settings_and_start_at_login_follows_setting() {
        let t = TestRoot::new("purge");
        let l = t.layout();
        let src = fake_exe(&t, b"MZ");
        Settings {
            start_at_login: false,
            ..Default::default()
        }
        .save(&l.settings_path())
        .unwrap();
        install(&l, &src, false).unwrap();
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
        let src = fake_exe(&t, b"MZ");
        std::fs::create_dir_all(&l.install_dir).unwrap();
        std::fs::write(l.install_dir.join(PORTABLE_MARKER), "").unwrap();
        install(&l, &src, false).unwrap();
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
        uninstall(&l, false, &fake_exe(&t, b"MZ")).unwrap();
        assert!(l.install_dir.join("keep.txt").exists());
    }

    #[test]
    fn delete_helper_never_puts_the_path_on_the_command_line() {
        let c = delete_helper_cmd();
        assert!(c.contains("/v:on"));
        assert!(c.contains("!GRAVESNIP_DELETE_DIR!"));
        assert!(!c.contains(":\\"));
    }
}
