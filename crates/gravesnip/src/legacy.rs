//! Cutover from the app's old name, snip-rs.
//!
//! - Data: `%LOCALAPPDATA%\snip-rs` moves to `%LOCALAPPDATA%\gravesnip`
//!   (the file work is `gravesnip_core::legacy`).
//! - Registration: the old HKCU handler keys (ProgIDs, Capabilities,
//!   RegisteredApplications, the toast AUMID, OpenWithProgids, the Run
//!   entry) are removed and ours are written in their place, but only
//!   when the old keys carry our own markers. UserChoice is only read,
//!   never written, and nothing of the Snipping Tool package (its `AppX…`
//!   ProgIDs, `ms-screenclip` / `ms-screensketch` under Classes) is
//!   touched: every key and value removed here has the old name in it.
//! - Installation: `--install` also removes an old per-user installation
//!   (`%LOCALAPPDATA%\Programs\snip-rs`, its Start menu shortcut and its
//!   Installed apps entry).
//!
//! Together with `gravesnip_core::legacy` this is the only code that still
//! names the old app. See docs/decisions.md, "Rename to gravesnip".

use crate::registration::{
    self, delete_tree, delete_value, key_exists, read_str, registered_exe, IMAGE_EXTS,
    REGISTERED_APPS, RUN,
};
use gravesnip_core::legacy::{migrate_data_dir, old_data_dir, DataMigration, OLD_NAME};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Registry::HKEY;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

const OLD_PROGIDS: [&str; 3] = [
    "snip-rs.screenclip",
    "snip-rs.screensketch",
    "snip-rs.image",
];
const OLD_PROGID_IMAGE: &str = "snip-rs.image";
const OLD_VENDOR_KEY: &str = "Software\\LoreanXavier\\snip-rs";
const OLD_CAPS: &str = "Software\\LoreanXavier\\snip-rs\\Capabilities";
const OLD_AUMID: &str = "LoreanXavier.snip-rs";
const OLD_EXE: &str = "snip-rs.exe";
const OLD_SHORTCUT: &str = "snip-rs.lnk";
const OLD_UNINSTALL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\snip-rs";
/// The old resident's single-instance mutex (no test suffix: only the
/// user's real old resident matters here).
const OLD_MUTEX: &str = "Local\\snip-rs.resident.v1";
const PUBLISHER: &str = "LoreanXavier";
const USER_CHOICE: &str = "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations";

/// Whether the old app's resident is running in this session.
pub fn old_resident_running() -> bool {
    unsafe {
        match OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            &HSTRING::from(OLD_MUTEX),
        ) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// Moves the old data folder that belongs to `new` over, if `new` does not
/// exist yet. `keep_old` (pass `old_resident_running()`) copies instead and
/// keeps the old folder, so a still running old app does not lose its
/// files. Writes what it did to `<new>\migration.log` and returns that line.
pub fn migrate_data(new: &Path, keep_old: bool) -> Option<String> {
    let old = old_data_dir(new)?;
    let line = match migrate_data_dir(&old, new, keep_old) {
        DataMigration::NothingToDo => return None,
        DataMigration::Moved => format!("moved {} to {}", old.display(), new.display()),
        DataMigration::Copied { old_kept } => format!(
            "copied {} to {}{}",
            old.display(),
            new.display(),
            match (old_kept, keep_old) {
                (false, _) => "; old folder deleted",
                (true, true) => "; old folder kept because the old app is running, delete it by hand once it is stopped",
                (true, false) => "; parts of the old folder could not be deleted and were left in place",
            }
        ),
        DataMigration::Failed(e) => format!("data migration failed, old folder untouched: {e}"),
    };
    log(new, &line);
    Some(line)
}

/// Appends a line to `<dir>\migration.log` (only if `dir` exists).
pub fn log(dir: &Path, line: &str) {
    if !dir.is_dir() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("migration.log"))
    {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let _ = writeln!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {line}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
    }
}

fn exe_is_old(cmd: &str) -> bool {
    registered_exe(cmd)
        .as_deref()
        .and_then(|p| {
            Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
        })
        .is_some_and(|n| n.eq_ignore_ascii_case(OLD_EXE))
}

fn progid_is_ours(root: HKEY, id: &str) -> bool {
    let base = format!("Software\\Classes\\{id}");
    read_str(
        root,
        &format!("{base}\\Application"),
        Some("AppUserModelID"),
    )
    .as_deref()
        == Some(OLD_AUMID)
        || read_str(root, &format!("{base}\\shell\\open\\command"), None)
            .is_some_and(|c| exe_is_old(&c))
}

fn run_entry_is_ours(root: HKEY) -> bool {
    read_str(root, RUN, Some(OLD_NAME)).is_some_and(|c| exe_is_old(&c))
}

/// True if any of the old app's registration is present and carries a
/// marker the old app wrote itself: its AUMID or exe name in a ProgID, its
/// Capabilities, its RegisteredApplications entry, its toast identity or
/// its Run entry.
pub fn old_registration_is_ours(root: HKEY) -> bool {
    OLD_PROGIDS.iter().any(|id| progid_is_ours(root, id))
        || read_str(root, OLD_CAPS, Some("ApplicationName")).as_deref() == Some(OLD_NAME)
        || read_str(root, REGISTERED_APPS, Some(OLD_NAME)).as_deref() == Some(OLD_CAPS)
        || read_str(
            root,
            &format!("Software\\Classes\\AppUserModelId\\{OLD_AUMID}"),
            Some("DisplayName"),
        )
        .as_deref()
            == Some(OLD_NAME)
        || run_entry_is_ours(root)
}

/// Whether the user's Default apps choice for ms-screenclip or
/// ms-screensketch names one of the old ProgIDs. Windows keeps it in
/// `UserChoice` (value `ProgId`) and, on current Windows 11 builds, in
/// `UserChoiceLatest\ProgId` (value `ProgId`); the latter is the one in
/// effect on the reference machine. Read only: neither is ever written.
fn user_choice_is_old(root: HKEY) -> bool {
    ["ms-screenclip", "ms-screensketch"].iter().any(|p| {
        ["UserChoice", "UserChoiceLatest\\ProgId"].iter().any(|k| {
            read_str(root, &format!("{USER_CHOICE}\\{p}\\{k}"), Some("ProgId"))
                .is_some_and(|id| OLD_PROGIDS.iter().any(|o| o.eq_ignore_ascii_case(&id)))
        })
    })
}

/// Removes the old app's handler keys. Every key or value removed has the
/// old name in its own name, and each one is checked to be ours.
fn remove_old_registration(root: HKEY) {
    for id in OLD_PROGIDS {
        let base = format!("Software\\Classes\\{id}");
        if key_exists(root, &base) && progid_is_ours(root, id) {
            delete_tree(root, &base);
        }
    }
    // Only if that ProgID is gone now (ours, or never there), so a foreign
    // key of the same name keeps its file associations.
    if !key_exists(root, &format!("Software\\Classes\\{OLD_PROGID_IMAGE}")) {
        for ext in IMAGE_EXTS {
            delete_value(
                root,
                &format!("Software\\Classes\\{ext}\\OpenWithProgids"),
                OLD_PROGID_IMAGE,
            );
        }
    }
    if read_str(root, OLD_CAPS, Some("ApplicationName")).as_deref() == Some(OLD_NAME) {
        delete_tree(root, OLD_VENDOR_KEY);
    }
    if read_str(root, REGISTERED_APPS, Some(OLD_NAME)).as_deref() == Some(OLD_CAPS) {
        delete_value(root, REGISTERED_APPS, OLD_NAME);
    }
    let aumid = format!("Software\\Classes\\AppUserModelId\\{OLD_AUMID}");
    if read_str(root, &aumid, Some("DisplayName")).as_deref() == Some(OLD_NAME) {
        delete_tree(root, &aumid);
    }
    if run_entry_is_ours(root) {
        delete_value(root, RUN, OLD_NAME);
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RegMigration {
    /// The old app's keys were found and removed.
    pub removed_old: bool,
    /// Our keys were written for `exe` (ours were missing or dangling).
    pub registered_new: bool,
    /// The user had picked the old app for ms-screenclip or
    /// ms-screensketch; that choice now names a ProgID that is gone, so
    /// they have to pick gravesnip once in Default apps.
    pub user_choice_was_old: bool,
}

/// Notes a registration migration in `<dir>\migration.log`.
pub fn log_registration(dir: &Path, m: &RegMigration) {
    if m.removed_old {
        log(dir, "replaced the snip-rs handler registration");
    }
    if m.user_choice_was_old {
        log(
            dir,
            "Default apps named the old snip-rs handler; pick gravesnip there again",
        );
    }
}

/// The startup repair, under `root` (HKCU, or a test key): removes the old
/// app's registration if it is ours, and registers `exe` if our own
/// registration is missing or dangling. A live registration of another
/// gravesnip copy is left as it is, as before the rename. The old
/// registration is migrated even when the old exe still exists.
pub fn migrate_registration_at(root: HKEY, exe: &Path) -> windows::core::Result<RegMigration> {
    let mut r = RegMigration {
        user_choice_was_old: user_choice_is_old(root),
        ..Default::default()
    };
    if old_registration_is_ours(root) {
        remove_old_registration(root);
        r.removed_old = true;
    }
    if registration::own_registration_is_dangling_at(root) {
        registration::register_at(root, exe)?;
        r.registered_new = true;
    }
    Ok(r)
}

/// For `--install`: removes the old app's registration (the installer
/// writes ours right after) and an old installation next to ours:
/// `<Programs>\snip-rs`, its Start menu shortcut and its Uninstall entry.
/// The old installation is left alone while the old app runs
/// (`old_running`, pass `old_resident_running()`), and its folder is only
/// deleted if it holds snip-rs.exe and `running` (this exe) is not inside
/// it. Returns lines for the install log.
pub fn remove_old_installation(
    root: HKEY,
    install_dir: &Path,
    start_menu_dir: &Path,
    running: &Path,
    old_running: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    if old_registration_is_ours(root) {
        remove_old_registration(root);
        out.push("removed the snip-rs handler registration".to_string());
    }
    if read_str(root, OLD_UNINSTALL, Some("Publisher")).as_deref() != Some(PUBLISHER) {
        return out;
    }
    let old_dir = read_str(root, OLD_UNINSTALL, Some("InstallLocation"))
        .map(PathBuf::from)
        .filter(|d| d.file_name().is_some_and(|n| n == OLD_NAME))
        .unwrap_or_else(|| install_dir.with_file_name(OLD_NAME));
    if old_running {
        out.push(format!(
            "old installation in {} left in place: snip-rs is running",
            old_dir.display()
        ));
        return out;
    }
    delete_tree(root, OLD_UNINSTALL);
    let _ = std::fs::remove_file(start_menu_dir.join(OLD_SHORTCUT));
    let inside = running
        .canonicalize()
        .ok()
        .zip(old_dir.canonicalize().ok())
        .is_some_and(|(r, d)| r.starts_with(d));
    if old_dir.join(OLD_EXE).is_file() && !inside {
        match std::fs::remove_dir_all(&old_dir) {
            Ok(()) => out.push(format!(
                "removed the old installation {}",
                old_dir.display()
            )),
            Err(e) => out.push(format!("could not remove {}: {e}", old_dir.display())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::open_test_root;
    use crate::registration::{set_str, AUMID, PROGID_CLIP};
    use windows::Win32::System::Registry::*;

    /// A throwaway key under HKCU that stands in for HKCU, deleted on drop.
    struct Root {
        key: String,
        root: HKEY,
        dir: PathBuf,
    }

    impl Root {
        fn new(name: &str) -> Root {
            let id = std::process::id();
            let key = format!("Software\\gravesnip-test\\legacy-ut-{name}-{id}");
            let dir = std::env::temp_dir().join(format!("gravesnip-legacy-ut-{name}-{id}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Root {
                root: open_test_root(&key).unwrap(),
                key,
                dir,
            }
        }
        fn read(&self, path: &str, name: Option<&str>) -> Option<String> {
            read_str(self.root, path, name)
        }
        fn exists(&self, path: &str) -> bool {
            key_exists(self.root, path)
        }
        /// A file standing in for an exe (registration only needs a path).
        fn exe(&self, sub: &str, name: &str) -> PathBuf {
            let p = self.dir.join(sub).join(name);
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

    /// What the old build's `register_at` and start-at-login wrote.
    fn seed_old(r: &Root, old_exe: &Path) {
        let exe = old_exe.display().to_string();
        for (id, desc) in [
            ("snip-rs.screenclip", "URL:ms-screenclip (snip-rs)"),
            ("snip-rs.screensketch", "URL:ms-screensketch (snip-rs)"),
            ("snip-rs.image", "Image (snip-rs)"),
        ] {
            let base = format!("Software\\Classes\\{id}");
            set_str(r.root, &base, None, desc).unwrap();
            set_str(
                r.root,
                &format!("{base}\\Application"),
                Some("AppUserModelID"),
                OLD_AUMID,
            )
            .unwrap();
            set_str(
                r.root,
                &format!("{base}\\shell\\open\\command"),
                None,
                &format!("\"{exe}\" \"%1\""),
            )
            .unwrap();
        }
        set_str(r.root, OLD_CAPS, Some("ApplicationName"), "snip-rs").unwrap();
        set_str(
            r.root,
            &format!("{OLD_CAPS}\\URLAssociations"),
            Some("ms-screenclip"),
            "snip-rs.screenclip",
        )
        .unwrap();
        set_str(r.root, REGISTERED_APPS, Some("snip-rs"), OLD_CAPS).unwrap();
        for ext in IMAGE_EXTS {
            set_str(
                r.root,
                &format!("Software\\Classes\\{ext}\\OpenWithProgids"),
                Some("snip-rs.image"),
                "",
            )
            .unwrap();
        }
        set_str(
            r.root,
            &format!("Software\\Classes\\AppUserModelId\\{OLD_AUMID}"),
            Some("DisplayName"),
            "snip-rs",
        )
        .unwrap();
        set_str(
            r.root,
            RUN,
            Some("snip-rs"),
            &format!("\"{exe}\" --background"),
        )
        .unwrap();
    }

    /// Keys of other apps (and of the Snipping Tool package) that must
    /// survive every migration.
    fn seed_foreign(r: &Root) {
        set_str(
            r.root,
            "Software\\Classes\\ms-screenclip",
            None,
            "URL:ms-screenclip",
        )
        .unwrap();
        set_str(
            r.root,
            "Software\\Classes\\ms-screenclip",
            Some("URL Protocol"),
            "",
        )
        .unwrap();
        set_str(
            r.root,
            "Software\\Classes\\.png\\OpenWithProgids",
            Some("AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62"),
            "",
        )
        .unwrap();
        set_str(r.root, RUN, Some("Other"), "\"C:\\other\\other.exe\"").unwrap();
        set_str(
            r.root,
            REGISTERED_APPS,
            Some("Other"),
            "Software\\Other\\Capabilities",
        )
        .unwrap();
    }

    fn assert_foreign_intact(r: &Root) {
        assert_eq!(
            r.read("Software\\Classes\\ms-screenclip", None).as_deref(),
            Some("URL:ms-screenclip")
        );
        assert_eq!(
            r.read(
                "Software\\Classes\\.png\\OpenWithProgids",
                Some("AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62")
            )
            .as_deref(),
            Some("")
        );
        assert!(r.read(RUN, Some("Other")).is_some());
        assert!(r.read(REGISTERED_APPS, Some("Other")).is_some());
    }

    fn assert_old_gone(r: &Root) {
        for id in OLD_PROGIDS {
            assert!(!r.exists(&format!("Software\\Classes\\{id}")), "{id}");
        }
        assert!(!r.exists(OLD_VENDOR_KEY));
        assert!(!r.exists(&format!("Software\\Classes\\AppUserModelId\\{OLD_AUMID}")));
        assert_eq!(r.read(REGISTERED_APPS, Some("snip-rs")), None);
        assert_eq!(r.read(RUN, Some("snip-rs")), None);
        for ext in IMAGE_EXTS {
            assert_eq!(
                r.read(
                    &format!("Software\\Classes\\{ext}\\OpenWithProgids"),
                    Some("snip-rs.image")
                ),
                None,
                "{ext}"
            );
        }
    }

    fn clip_cmd(r: &Root) -> Option<String> {
        r.read(
            &format!("Software\\Classes\\{PROGID_CLIP}\\shell\\open\\command"),
            None,
        )
    }

    #[test]
    fn old_registration_is_replaced_even_while_its_exe_exists() {
        let r = Root::new("migrate");
        let old_exe = r.exe("old", "snip-rs.exe");
        let new_exe = r.exe("new", "gravesnip.exe");
        seed_old(&r, &old_exe);
        seed_foreign(&r);
        assert!(old_registration_is_ours(r.root));
        assert!(registration::registration_is_dangling_at(r.root));

        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert_eq!(
            m,
            RegMigration {
                removed_old: true,
                registered_new: true,
                user_choice_was_old: false
            }
        );
        assert_old_gone(&r);
        assert_foreign_intact(&r);
        assert_eq!(
            clip_cmd(&r),
            Some(format!("\"{}\" \"%1\"", new_exe.display()))
        );
        assert_eq!(
            r.read(
                &format!("Software\\Classes\\AppUserModelId\\{AUMID}"),
                Some("DisplayName")
            )
            .as_deref(),
            Some("gravesnip")
        );
        // Nothing left to repair on the next start.
        assert!(!registration::registration_is_dangling_at(r.root));
        assert_eq!(
            migrate_registration_at(r.root, &new_exe).unwrap(),
            RegMigration::default()
        );
        // UserChoice is never created.
        assert!(!r.exists(USER_CHOICE));
    }

    #[test]
    fn nothing_old_means_only_the_usual_repair() {
        let r = Root::new("noop");
        let new_exe = r.exe("new", "gravesnip.exe");
        seed_foreign(&r);
        assert!(!old_registration_is_ours(r.root));
        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert!(!m.removed_old && m.registered_new);
        assert_foreign_intact(&r);
        assert!(!r.exists(USER_CHOICE));
    }

    #[test]
    fn a_live_gravesnip_registration_is_not_taken_over() {
        let r = Root::new("live");
        let old_exe = r.exe("old", "snip-rs.exe");
        let installed = r.exe("installed", "gravesnip.exe");
        let dev = r.exe("dev", "gravesnip.exe");
        registration::register_at(r.root, &installed).unwrap();
        seed_old(&r, &old_exe);
        let m = migrate_registration_at(r.root, &dev).unwrap();
        assert!(m.removed_old && !m.registered_new);
        assert_old_gone(&r);
        assert_eq!(
            clip_cmd(&r),
            Some(format!("\"{}\" \"%1\"", installed.display()))
        );
    }

    #[test]
    fn keys_without_our_markers_are_left_alone() {
        let r = Root::new("foreign");
        let new_exe = r.exe("new", "gravesnip.exe");
        // Same ProgID name, but neither our AUMID nor our exe.
        let base = "Software\\Classes\\snip-rs.screenclip";
        set_str(
            r.root,
            &format!("{base}\\shell\\open\\command"),
            None,
            "\"C:\\x\\other.exe\" \"%1\"",
        )
        .unwrap();
        set_str(
            r.root,
            "Software\\Classes\\.png\\OpenWithProgids",
            Some("snip-rs.image"),
            "",
        )
        .unwrap();
        set_str(r.root, RUN, Some("snip-rs"), "\"C:\\x\\other.exe\"").unwrap();
        assert!(!old_registration_is_ours(r.root));
        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert!(!m.removed_old);
        assert!(r.exists(base));
        assert!(r.read(RUN, Some("snip-rs")).is_some());
        assert!(r
            .read(
                "Software\\Classes\\.png\\OpenWithProgids",
                Some("snip-rs.image")
            )
            .is_some());
    }

    #[test]
    fn user_choice_of_the_old_progid_is_reported_and_left_alone() {
        let r = Root::new("choice");
        let old_exe = r.exe("old", "snip-rs.exe");
        let new_exe = r.exe("new", "gravesnip.exe");
        seed_old(&r, &old_exe);
        let uc = format!("{USER_CHOICE}\\ms-screenclip\\UserChoice");
        set_str(r.root, &uc, Some("ProgId"), "snip-rs.screenclip").unwrap();
        set_str(r.root, &uc, Some("Hash"), "abc=").unwrap();
        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert!(m.user_choice_was_old && m.removed_old);
        assert_eq!(
            r.read(&uc, Some("ProgId")).as_deref(),
            Some("snip-rs.screenclip")
        );
        assert_eq!(r.read(&uc, Some("Hash")).as_deref(), Some("abc="));

        // The Snipping Tool's own choice is not reported.
        set_str(
            r.root,
            &uc,
            Some("ProgId"),
            "AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62",
        )
        .unwrap();
        assert!(!user_choice_is_old(r.root));

        // The newer UserChoiceLatest layout, as on the reference machine:
        // UserChoice names Snipping Tool, UserChoiceLatest names us.
        let latest = format!("{USER_CHOICE}\\ms-screenclip\\UserChoiceLatest");
        set_str(r.root, &latest, Some("Hash"), "def=").unwrap();
        set_str(
            r.root,
            &format!("{latest}\\ProgId"),
            Some("ProgId"),
            "snip-rs.screenclip",
        )
        .unwrap();
        assert!(user_choice_is_old(r.root));
        seed_old(&r, &old_exe);
        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert!(m.user_choice_was_old && m.removed_old);
        assert_eq!(
            r.read(&format!("{latest}\\ProgId"), Some("ProgId"))
                .as_deref(),
            Some("snip-rs.screenclip")
        );
        assert_eq!(r.read(&latest, Some("Hash")).as_deref(), Some("def="));
    }

    #[test]
    fn installer_removes_an_old_installation() {
        let r = Root::new("install");
        let local = r.dir.join("local");
        let old_exe = r.exe("local\\Programs\\snip-rs", "snip-rs.exe");
        let start_menu = r.dir.join("Start Menu");
        std::fs::create_dir_all(&start_menu).unwrap();
        std::fs::write(start_menu.join(OLD_SHORTCUT), b"lnk").unwrap();
        std::fs::write(start_menu.join("gravesnip.lnk"), b"lnk").unwrap();
        seed_old(&r, &old_exe);
        set_str(r.root, OLD_UNINSTALL, Some("Publisher"), PUBLISHER).unwrap();
        set_str(
            r.root,
            OLD_UNINSTALL,
            Some("InstallLocation"),
            &old_exe.parent().unwrap().display().to_string(),
        )
        .unwrap();
        let new_dir = local.join("Programs").join("gravesnip");
        let running = r.exe("download", "gravesnip-9.9.9-x64-setup.exe");

        let log = remove_old_installation(r.root, &new_dir, &start_menu, &running, false);
        assert_eq!(log.len(), 2, "{log:?}");
        assert_old_gone(&r);
        assert!(!r.exists(OLD_UNINSTALL));
        assert!(!old_exe.parent().unwrap().exists());
        assert!(!start_menu.join(OLD_SHORTCUT).exists());
        assert!(start_menu.join("gravesnip.lnk").exists());
    }

    #[test]
    fn installer_leaves_the_old_installation_while_it_runs() {
        let r = Root::new("install-running");
        let old_exe = r.exe("Programs\\snip-rs", "snip-rs.exe");
        set_str(r.root, OLD_UNINSTALL, Some("Publisher"), PUBLISHER).unwrap();
        let running = r.exe("download", "setup.exe");
        remove_old_installation(
            r.root,
            &r.dir.join("Programs").join("gravesnip"),
            &r.dir,
            &running,
            true,
        );
        assert!(r.exists(OLD_UNINSTALL));
        assert!(old_exe.is_file());
    }

    #[test]
    fn installer_keeps_a_foreign_uninstall_entry() {
        let r = Root::new("install-foreign");
        let old_dir = r.dir.join("Programs").join("snip-rs");
        r.exe("Programs\\snip-rs", "snip-rs.exe");
        set_str(r.root, OLD_UNINSTALL, Some("Publisher"), "Someone else").unwrap();
        let running = r.exe("download", "setup.exe");
        remove_old_installation(
            r.root,
            &r.dir.join("Programs").join("gravesnip"),
            &r.dir,
            &running,
            false,
        );
        assert!(r.exists(OLD_UNINSTALL));
        assert!(old_dir.join("snip-rs.exe").is_file());
    }

    #[test]
    fn data_is_moved_next_to_a_data_dir_override() {
        // As with GRAVESNIP_DATA_DIR=<tmp>\gravesnip: the old folder is
        // <tmp>\snip-rs, never the real profile.
        let r = Root::new("data");
        let (old, new) = (r.dir.join("snip-rs"), r.dir.join("gravesnip"));
        std::fs::create_dir_all(old.join("temp")).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        std::fs::write(old.join("temp").join("a.png"), b"x").unwrap();
        let line = migrate_data(&new, false).expect("migrated");
        assert!(line.starts_with("moved"), "{line}");
        assert!(!old.exists());
        assert!(new.join("settings.json").is_file());
        assert!(new.join("temp").join("a.png").is_file());
        assert!(std::fs::read_to_string(new.join("migration.log"))
            .unwrap()
            .contains(&line));
        assert_eq!(migrate_data(&new, false), None);
        // A portable data folder has no old counterpart.
        assert_eq!(migrate_data(&r.dir.join("data"), false), None);

        // While the old app runs: copied, old folder kept.
        let new2 = r.dir.join("second").join("gravesnip");
        let old2 = r.dir.join("second").join("snip-rs");
        std::fs::create_dir_all(&old2).unwrap();
        std::fs::write(old2.join("settings.json"), "{}").unwrap();
        let line = migrate_data(&new2, true).expect("migrated");
        assert!(line.contains("kept"), "{line}");
        assert!(new2.join("settings.json").is_file());
        assert!(old2.join("settings.json").is_file());
    }
}
