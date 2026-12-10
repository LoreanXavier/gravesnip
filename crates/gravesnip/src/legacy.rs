//! Cutover from the app's old name, snip-rs.
//!
//! - Data: `%LOCALAPPDATA%\snip-rs` moves to `%LOCALAPPDATA%\gravesnip`
//!   (the file work is `gravesnip_core::legacy`).
//! - Registration: the old HKCU handler keys (image ProgID, Capabilities,
//!   RegisteredApplications, the toast AUMID, OpenWithProgids, the Run
//!   entry) are removed and ours are written in their place, but only
//!   when the old keys carry our own markers. The old protocol ProgIDs
//!   that the user's Default apps choice names stay as legacy aliases,
//!   repointed at gravesnip.exe (see `ALIASES`). UserChoice and
//!   UserChoiceLatest are only read, never written, and nothing of the
//!   Snipping Tool package (its `AppX…` ProgIDs, `ms-screenclip` /
//!   `ms-screensketch` under Classes) is touched: every key and value
//!   removed here has the old name in it.
//! - Installation: `--install` also removes an old per-user installation
//!   (`%LOCALAPPDATA%\Programs\snip-rs`, its Start menu shortcut and its
//!   Installed apps entry).
//!
//! Together with `gravesnip_core::legacy` this is the only code that still
//! names the old app. See docs/decisions.md, "Rename to gravesnip".

use crate::registration::{
    self, delete_tree, delete_value, key_exists, read_str, registered_exe, set_str, APP_NAME,
    AUMID, CAPS, IMAGE_EXTS, PROGID_CLIP, PROGID_SKETCH, REGISTERED_APPS, RUN,
};
use gravesnip_core::legacy::{migrate_data_dir, old_data_dir, DataMigration, OLD_NAME};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Registry::HKEY;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

/// Legacy aliases: the old handler ProgIDs, with their protocol and the
/// ProgID of ours that replaces them. While the user's Default apps choice
/// (UserChoice or UserChoiceLatest) names one, it stays registered as an
/// alias of ours: same name, but it opens gravesnip.exe and carries our
/// AUMID. Windows then keeps sending Win+Shift+S to us with no re-pick,
/// because the choice (and its hash) still names an existing ProgID. Once
/// the choice names anything else, the alias is removed.
const ALIASES: [(&str, &str, &str); 2] = [
    ("ms-screenclip", "snip-rs.screenclip", PROGID_CLIP),
    ("ms-screensketch", "snip-rs.screensketch", PROGID_SKETCH),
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

fn classes(id: &str) -> String {
    format!("Software\\Classes\\{id}")
}

/// The exe a ProgID's open command starts.
fn progid_exe(root: HKEY, id: &str) -> Option<String> {
    read_str(
        root,
        &format!("{}\\shell\\open\\command", classes(id)),
        None,
    )
    .and_then(|c| registered_exe(&c))
}

fn same_path(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// A ProgID the old app wrote: its AUMID or its exe name.
fn progid_is_old(root: HKEY, id: &str) -> bool {
    let base = classes(id);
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

/// An alias is ours if the old app wrote it, or if we already repointed it
/// (it then carries our AUMID).
fn alias_is_ours(root: HKEY, id: &str) -> bool {
    key_exists(root, &classes(id))
        && (progid_is_old(root, id)
            || read_str(
                root,
                &format!("{}\\Application", classes(id)),
                Some("AppUserModelID"),
            )
            .as_deref()
                == Some(AUMID))
}

/// Whether the user's Default apps choice for `protocol` names `progid`.
/// Windows keeps it in `UserChoice` (value `ProgId`) and, on current
/// Windows 11 builds, in `UserChoiceLatest\ProgId` (value `ProgId`); the
/// latter is the one in effect on the reference machine. Read only:
/// neither is ever written.
fn choice_names(root: HKEY, protocol: &str, progid: &str) -> bool {
    ["UserChoice", "UserChoiceLatest\\ProgId"].iter().any(|k| {
        read_str(
            root,
            &format!("{USER_CHOICE}\\{protocol}\\{k}"),
            Some("ProgId"),
        )
        .is_some_and(|id| id.eq_ignore_ascii_case(progid))
    })
}

fn run_entry_is_ours(root: HKEY) -> bool {
    read_str(root, RUN, Some(OLD_NAME)).is_some_and(|c| exe_is_old(&c))
}

/// Old keys other than the aliases that carry a marker the old app wrote
/// itself: its image ProgID, its Capabilities, its RegisteredApplications
/// entry, its toast identity or its Run entry.
fn old_keys_present(root: HKEY) -> bool {
    progid_is_old(root, OLD_PROGID_IMAGE)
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

/// True if something of the old name needs work at startup:
/// - old keys other than the aliases are present (to remove);
/// - an alias of ours that the user's choice no longer names (to remove);
/// - an alias the choice names that points at another exe than our own
///   registration, or that our Capabilities do not map (to repoint).
pub fn needs_migration(root: HKEY) -> bool {
    if old_keys_present(root) {
        return true;
    }
    let own = registration::own_exe_at(root);
    ALIASES.iter().any(|(protocol, id, _)| {
        if !alias_is_ours(root, id) {
            return false;
        }
        if !choice_names(root, protocol, id) {
            return true;
        }
        let points_at_own = own
            .as_deref()
            .zip(progid_exe(root, id))
            .is_some_and(|(o, a)| same_path(o, &a));
        let mapped = read_str(root, &format!("{CAPS}\\URLAssociations"), Some(protocol))
            .is_some_and(|v| v.eq_ignore_ascii_case(id));
        !points_at_own || !mapped
    })
}

/// True if the user's choice `progid` (from `current_handler`) is one of
/// our aliases and it opens `exe`. Then we are the default handler.
pub fn alias_resolves_to(root: HKEY, progid: &str, exe: &str) -> bool {
    ALIASES.iter().any(|(_, id, _)| {
        id.eq_ignore_ascii_case(progid)
            && alias_is_ours(root, id)
            && progid_exe(root, id).is_some_and(|a| same_path(&a, exe))
    })
}

/// Keeps or removes the aliases for `exe` (called by `register_at` after
/// it wrote our own keys). An alias of ours that the user's choice names
/// is pointed at `exe`, gets our AUMID, and our Capabilities map its
/// protocol to it, so Default apps lists gravesnip for that choice. Any
/// other alias of ours is removed and the protocol maps to our ProgID.
/// Returns the aliases kept.
pub fn apply_aliases(root: HKEY, exe: &Path) -> windows::core::Result<Vec<&'static str>> {
    let mut kept = Vec::new();
    let assoc = format!("{CAPS}\\URLAssociations");
    for (protocol, id, ours) in ALIASES {
        if !alias_is_ours(root, id) {
            continue;
        }
        if choice_names(root, protocol, id) {
            registration::progid(
                root,
                id,
                &format!("URL:{protocol} ({APP_NAME})"),
                &exe.display().to_string(),
                true,
            )?;
            set_str(root, &assoc, Some(protocol), id)?;
            kept.push(id);
        } else {
            delete_tree(root, &classes(id));
            set_str(root, &assoc, Some(protocol), ours)?;
        }
    }
    Ok(kept)
}

/// The Classes keys of the aliases (for `registration::Snapshot`).
pub fn alias_keys() -> Vec<String> {
    ALIASES.iter().map(|(_, id, _)| classes(id)).collect()
}

/// Removes every alias of ours (for `--uninstall` / `--unregister`).
pub fn remove_aliases(root: HKEY) {
    for (_, id, _) in ALIASES {
        if alias_is_ours(root, id) {
            delete_tree(root, &classes(id));
        }
    }
}

/// Removes the old app's keys other than the aliases. Every key or value
/// removed has the old name in its own name, and each one is checked to be
/// ours. Returns whether there was anything.
fn remove_old_keys(root: HKEY) -> bool {
    if !old_keys_present(root) {
        return false;
    }
    if progid_is_old(root, OLD_PROGID_IMAGE) {
        delete_tree(root, &classes(OLD_PROGID_IMAGE));
    }
    // Only if that ProgID is gone now (ours, or never there), so a foreign
    // key of the same name keeps its file associations.
    if !key_exists(root, &classes(OLD_PROGID_IMAGE)) {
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
    true
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RegMigration {
    /// Old keys other than the aliases were found and removed.
    pub removed_old: bool,
    /// Our keys were written for `exe` (ours were missing or dangling).
    pub registered_new: bool,
    /// Aliases kept because the user's Default apps choice names them.
    pub aliases: Vec<&'static str>,
}

/// Notes a registration migration in `<dir>\migration.log`.
pub fn log_registration(dir: &Path, m: &RegMigration) {
    if m.removed_old {
        log(dir, "removed the snip-rs handler registration");
    }
    for a in &m.aliases {
        log(
            dir,
            &format!("kept {a} as an alias of gravesnip: Default apps names it"),
        );
    }
}

/// The startup repair, under `root` (HKCU, or a test key):
/// - removes the old app's keys other than the aliases, if they are ours;
/// - registers `exe` if our own registration is missing or dangling;
/// - keeps the aliases the user's choice names, pointed at the exe of our
///   own registration, and removes the others.
///
/// A live registration of another gravesnip copy is left as it is, as
/// before the rename, and aliases follow it. The old registration is
/// migrated even when the old exe still exists.
pub fn migrate_registration_at(root: HKEY, exe: &Path) -> windows::core::Result<RegMigration> {
    let mut r = RegMigration {
        removed_old: remove_old_keys(root),
        ..Default::default()
    };
    if registration::own_registration_is_dangling_at(root) {
        registration::register_at(root, exe)?;
        r.registered_new = true;
    } else if let Some(own) = registration::own_exe_at(root) {
        apply_aliases(root, Path::new(&own))?;
    }
    r.aliases = ALIASES
        .iter()
        .filter(|(p, id, _)| alias_is_ours(root, id) && choice_names(root, p, id))
        .map(|(_, id, _)| *id)
        .collect();
    Ok(r)
}

/// For `--install`: removes the old app's keys other than the aliases (the
/// installer's `register_at` right after keeps or removes those) and an old installation next to ours:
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
    if remove_old_keys(root) {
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
        for id in [
            "snip-rs.screenclip",
            "snip-rs.screensketch",
            "snip-rs.image",
        ] {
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
        assert!(needs_migration(r.root));
        assert!(registration::registration_is_dangling_at(r.root));

        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert_eq!(
            m,
            RegMigration {
                removed_old: true,
                registered_new: true,
                aliases: vec![],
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
        assert!(!needs_migration(r.root));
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
        // Even if the user's choice names it, it is not ours to repoint.
        seed_choice(&r);
        assert!(!needs_migration(r.root));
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

    fn alias_cmd(r: &Root) -> Option<String> {
        r.read(
            "Software\\Classes\\snip-rs.screenclip\\shell\\open\\command",
            None,
        )
    }

    fn assoc(r: &Root, protocol: &str) -> Option<String> {
        r.read(&format!("{CAPS}\\URLAssociations"), Some(protocol))
    }

    /// The reference machine's layout: UserChoice still names Snipping
    /// Tool, UserChoiceLatest (the choice in effect) names the old ProgID.
    fn seed_choice(r: &Root) -> (String, String) {
        let uc = format!("{USER_CHOICE}\\ms-screenclip\\UserChoice");
        set_str(
            r.root,
            &uc,
            Some("ProgId"),
            "AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62",
        )
        .unwrap();
        set_str(r.root, &uc, Some("Hash"), "abc=").unwrap();
        let latest = format!("{USER_CHOICE}\\ms-screenclip\\UserChoiceLatest");
        set_str(r.root, &latest, Some("Hash"), "def=").unwrap();
        set_str(
            r.root,
            &format!("{latest}\\ProgId"),
            Some("ProgId"),
            "snip-rs.screenclip",
        )
        .unwrap();
        (uc, latest)
    }

    fn assert_choice_untouched(r: &Root, uc: &str, latest: &str) {
        assert_eq!(
            r.read(uc, Some("ProgId")).as_deref(),
            Some("AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62")
        );
        assert_eq!(r.read(uc, Some("Hash")).as_deref(), Some("abc="));
        assert_eq!(r.read(latest, Some("Hash")).as_deref(), Some("def="));
        assert_eq!(
            r.read(&format!("{latest}\\ProgId"), Some("ProgId"))
                .as_deref(),
            Some("snip-rs.screenclip")
        );
    }

    #[test]
    fn chosen_old_progid_stays_as_an_alias_of_gravesnip() {
        let r = Root::new("alias");
        let old_exe = r.exe("old", "snip-rs.exe");
        let new_exe = r.exe("new", "gravesnip.exe");
        let other = r.exe("other", "gravesnip.exe");
        let new_s = new_exe.display().to_string();
        seed_old(&r, &old_exe);
        seed_foreign(&r);
        let (uc, latest) = seed_choice(&r);
        assert!(registration::registration_is_dangling_at(r.root));

        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert_eq!(
            m,
            RegMigration {
                removed_old: true,
                registered_new: true,
                aliases: vec!["snip-rs.screenclip"],
            }
        );
        // The alias opens the new exe with our identity, so the choice in
        // effect resolves to us: no prompt.
        assert_eq!(alias_cmd(&r), Some(format!("\"{new_s}\" \"%1\"")));
        assert_eq!(
            r.read(
                "Software\\Classes\\snip-rs.screenclip\\Application",
                Some("AppUserModelID")
            )
            .as_deref(),
            Some(AUMID)
        );
        assert!(alias_resolves_to(r.root, "snip-rs.screenclip", &new_s));
        assert!(!alias_resolves_to(
            r.root,
            "AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62",
            &new_s
        ));
        // Our own ProgIDs are there too; Default apps lists gravesnip for
        // ms-screenclip through the alias.
        assert_eq!(clip_cmd(&r), Some(format!("\"{new_s}\" \"%1\"")));
        assert_eq!(
            assoc(&r, "ms-screenclip").as_deref(),
            Some("snip-rs.screenclip")
        );
        assert_eq!(assoc(&r, "ms-screensketch").as_deref(), Some(PROGID_SKETCH));
        assert_eq!(
            r.read(REGISTERED_APPS, Some("gravesnip")).as_deref(),
            Some(CAPS)
        );
        // Everything else of the old name is gone.
        assert!(!r.exists("Software\\Classes\\snip-rs.screensketch"));
        assert!(!r.exists("Software\\Classes\\snip-rs.image"));
        assert!(!r.exists(OLD_VENDOR_KEY));
        assert!(!r.exists(&format!("Software\\Classes\\AppUserModelId\\{OLD_AUMID}")));
        assert_eq!(r.read(REGISTERED_APPS, Some("snip-rs")), None);
        assert_eq!(r.read(RUN, Some("snip-rs")), None);
        assert_foreign_intact(&r);
        assert_choice_untouched(&r, &uc, &latest);
        assert!(!registration::registration_is_dangling_at(r.root));

        // An alias that points at another exe is dangling and repointed.
        set_str(
            r.root,
            "Software\\Classes\\snip-rs.screenclip\\shell\\open\\command",
            None,
            &format!("\"{}\" \"%1\"", other.display()),
        )
        .unwrap();
        assert!(!alias_resolves_to(r.root, "snip-rs.screenclip", &new_s));
        assert!(registration::registration_is_dangling_at(r.root));
        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert!(!m.removed_old && !m.registered_new);
        assert_eq!(alias_cmd(&r), Some(format!("\"{new_s}\" \"%1\"")));
        assert!(!registration::registration_is_dangling_at(r.root));

        // Registering again (--register, --install) keeps the alias mapped.
        registration::register_at(r.root, &new_exe).unwrap();
        assert_eq!(
            assoc(&r, "ms-screenclip").as_deref(),
            Some("snip-rs.screenclip")
        );
        assert!(!registration::registration_is_dangling_at(r.root));
        assert_choice_untouched(&r, &uc, &latest);

        // Once the user picks something else, the alias goes.
        set_str(
            r.root,
            &format!("{latest}\\ProgId"),
            Some("ProgId"),
            PROGID_CLIP,
        )
        .unwrap();
        assert!(registration::registration_is_dangling_at(r.root));
        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert!(m.aliases.is_empty());
        assert!(!r.exists("Software\\Classes\\snip-rs.screenclip"));
        assert_eq!(assoc(&r, "ms-screenclip").as_deref(), Some(PROGID_CLIP));
        assert!(!registration::registration_is_dangling_at(r.root));
    }

    #[test]
    fn alias_follows_a_live_gravesnip_registration() {
        let r = Root::new("alias-live");
        let old_exe = r.exe("old", "snip-rs.exe");
        let installed = r.exe("installed", "gravesnip.exe");
        let dev = r.exe("dev", "gravesnip.exe");
        registration::register_at(r.root, &installed).unwrap();
        seed_old(&r, &old_exe);
        seed_choice(&r);
        let m = migrate_registration_at(r.root, &dev).unwrap();
        assert!(m.removed_old && !m.registered_new);
        assert_eq!(m.aliases, vec!["snip-rs.screenclip"]);
        assert_eq!(
            alias_cmd(&r),
            Some(format!("\"{}\" \"%1\"", installed.display()))
        );
    }

    #[test]
    fn old_userchoice_layout_and_unregister() {
        let r = Root::new("alias-unreg");
        let old_exe = r.exe("old", "snip-rs.exe");
        let new_exe = r.exe("new", "gravesnip.exe");
        seed_old(&r, &old_exe);
        // Only the older UserChoice key names the old ProgID.
        let uc = format!("{USER_CHOICE}\\ms-screensketch\\UserChoice");
        set_str(r.root, &uc, Some("ProgId"), "snip-rs.screensketch").unwrap();
        let m = migrate_registration_at(r.root, &new_exe).unwrap();
        assert_eq!(m.aliases, vec!["snip-rs.screensketch"]);
        assert!(!r.exists("Software\\Classes\\snip-rs.screenclip"));
        assert_eq!(
            assoc(&r, "ms-screensketch").as_deref(),
            Some("snip-rs.screensketch")
        );
        // Uninstall removes the alias with the rest; the choice stays.
        registration::unregister_at(r.root);
        assert!(!r.exists("Software\\Classes\\snip-rs.screensketch"));
        assert!(!r.exists(&format!("Software\\Classes\\{PROGID_CLIP}")));
        assert_eq!(
            r.read(&uc, Some("ProgId")).as_deref(),
            Some("snip-rs.screensketch")
        );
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
        // As in install(): register_at right after removes unchosen aliases.
        registration::register_at(r.root, &new_dir.join("gravesnip.exe")).unwrap();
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
