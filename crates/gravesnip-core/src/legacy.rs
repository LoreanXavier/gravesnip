//! Moving the data folder over from the app's old name, snip-rs.
//!
//! The old build kept everything in `%LOCALAPPDATA%\snip-rs`; this one
//! uses `%LOCALAPPDATA%\gravesnip`. The old folder is always the sibling
//! named `snip-rs` of a data folder named `gravesnip`, which also covers
//! the `GRAVESNIP_DATA_DIR` override and the installer's test root. The
//! portable data folder (`data\` next to the exe) has the same name under
//! both builds, so it needs nothing.
//!
//! This module and `crates/gravesnip/src/legacy.rs` are the only places
//! that still name the old app.

use std::path::{Path, PathBuf};

/// The old app name, which was also its data folder name.
pub const OLD_NAME: &str = "snip-rs";
/// The data folder name of this build.
pub const NEW_NAME: &str = "gravesnip";

/// The old data folder that belongs to `new`, if `new` is a folder named
/// `gravesnip` (any other name, such as the portable `data`, has none).
pub fn old_data_dir(new: &Path) -> Option<PathBuf> {
    let name = new.file_name()?.to_str()?;
    if !name.eq_ignore_ascii_case(NEW_NAME) {
        return None;
    }
    Some(new.with_file_name(OLD_NAME))
}

#[derive(Debug, PartialEq, Eq)]
pub enum DataMigration {
    /// The new folder exists already, or there is no old one.
    NothingToDo,
    /// The old folder was renamed to the new one.
    Moved,
    /// The old folder was copied. `old_kept` says the old folder is still
    /// there, either on purpose (`keep_old`) or because some of it could
    /// not be deleted.
    Copied { old_kept: bool },
    /// Nothing was changed; the old folder is untouched.
    Failed(String),
}

/// Moves `old` to `new` when `new` does not exist and `old` does.
///
/// A rename is tried first. If it fails (a file is open, another volume),
/// the folder is copied to `<new>.migrating` and that is renamed to `new`,
/// so `new` only ever appears complete; then `old` is deleted as far as
/// possible. `keep_old` copies without deleting, for when the old app is
/// still running and using `old`.
///
/// Never deletes anything in `old` that was not copied first, and never
/// touches an existing `new`.
pub fn migrate_data_dir(old: &Path, new: &Path, keep_old: bool) -> DataMigration {
    if new.exists() || !old.is_dir() {
        return DataMigration::NothingToDo;
    }
    if let Some(parent) = new.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return DataMigration::Failed(format!("create {}: {e}", parent.display()));
        }
    }
    if !keep_old && std::fs::rename(old, new).is_ok() {
        return DataMigration::Moved;
    }
    let mut staging = new.as_os_str().to_owned();
    staging.push(".migrating");
    let staging = PathBuf::from(staging);
    // Left over from an earlier attempt that did not finish; `old` is
    // still complete because nothing is deleted before the final rename.
    let _ = std::fs::remove_dir_all(&staging);
    if let Err(e) = copy_tree(old, &staging) {
        let _ = std::fs::remove_dir_all(&staging);
        return DataMigration::Failed(format!("copy {}: {e}", old.display()));
    }
    if let Err(e) = std::fs::rename(&staging, new) {
        let _ = std::fs::remove_dir_all(&staging);
        return DataMigration::Failed(format!("rename {}: {e}", staging.display()));
    }
    let old_kept = keep_old || std::fs::remove_dir_all(old).is_err();
    DataMigration::Copied { old_kept }
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let to = dst.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &to)?;
        } else {
            std::fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "gravesnip-core-legacy-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// An old data folder as the old build left it.
    fn seed_old(old: &Path) {
        std::fs::create_dir_all(old.join("temp")).unwrap();
        std::fs::create_dir_all(old.join("share").join("a")).unwrap();
        std::fs::write(old.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
        std::fs::write(old.join("overlay.json"), "{}").unwrap();
        std::fs::write(old.join("metrics.jsonl"), "{\"t\":1}\n").unwrap();
        std::fs::write(old.join("temp").join("clip.png"), b"png").unwrap();
        std::fs::write(old.join("share").join("a").join("x.txt"), "x").unwrap();
    }

    fn assert_seeded(new: &Path) {
        assert_eq!(
            std::fs::read_to_string(new.join("settings.json")).unwrap(),
            r#"{"theme":"dark"}"#
        );
        assert!(new.join("overlay.json").is_file());
        assert!(new.join("metrics.jsonl").is_file());
        assert!(new.join("temp").join("clip.png").is_file());
        assert!(new.join("share").join("a").join("x.txt").is_file());
    }

    #[test]
    fn old_dir_is_the_sibling_of_a_gravesnip_folder() {
        let base = Path::new(r"C:\Users\u\AppData\Local");
        assert_eq!(
            old_data_dir(&base.join("gravesnip")),
            Some(base.join("snip-rs"))
        );
        // The portable folder keeps its name; an arbitrary override too.
        assert_eq!(old_data_dir(Path::new(r"C:\apps\gravesnip\data")), None);
        assert_eq!(old_data_dir(Path::new(r"C:\tmp\elsewhere")), None);
    }

    #[test]
    fn moves_everything_when_only_the_old_folder_exists() {
        let d = tmpdir("move");
        let (old, new) = (d.join("snip-rs"), d.join("gravesnip"));
        seed_old(&old);
        assert_eq!(old_data_dir(&new).as_deref(), Some(old.as_path()));
        assert_eq!(migrate_data_dir(&old, &new, false), DataMigration::Moved);
        assert_seeded(&new);
        assert!(!old.exists());
        // Second start: nothing left to do.
        assert_eq!(
            migrate_data_dir(&old, &new, false),
            DataMigration::NothingToDo
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn never_touches_an_existing_new_folder() {
        let d = tmpdir("both");
        let (old, new) = (d.join("snip-rs"), d.join("gravesnip"));
        seed_old(&old);
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("settings.json"), "{}").unwrap();
        assert_eq!(
            migrate_data_dir(&old, &new, false),
            DataMigration::NothingToDo
        );
        assert_eq!(
            std::fs::read_to_string(new.join("settings.json")).unwrap(),
            "{}"
        );
        assert!(old.join("settings.json").is_file(), "old left alone");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nothing_to_do_without_an_old_folder() {
        let d = tmpdir("none");
        let new = d.join("gravesnip");
        assert_eq!(
            migrate_data_dir(&d.join("snip-rs"), &new, false),
            DataMigration::NothingToDo
        );
        assert!(!new.exists(), "no empty folder is created");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keep_old_copies_and_leaves_the_old_folder() {
        let d = tmpdir("keep");
        let (old, new) = (d.join("snip-rs"), d.join("gravesnip"));
        seed_old(&old);
        // A half finished earlier attempt is replaced, not merged.
        std::fs::create_dir_all(d.join("gravesnip.migrating")).unwrap();
        std::fs::write(d.join("gravesnip.migrating").join("stale"), "").unwrap();
        assert_eq!(
            migrate_data_dir(&old, &new, true),
            DataMigration::Copied { old_kept: true }
        );
        assert_seeded(&new);
        assert!(!new.join("stale").exists());
        assert!(!d.join("gravesnip.migrating").exists());
        assert!(old.join("settings.json").is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn copies_when_the_rename_fails() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tmpdir("locked");
        let (old, new) = (d.join("snip-rs"), d.join("gravesnip"));
        seed_old(&old);
        // A file held open without FILE_SHARE_DELETE, as a still running
        // old build could, makes the folder rename fail.
        let f = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ
            .open(old.join("metrics.jsonl"))
            .unwrap();
        let r = migrate_data_dir(&old, &new, false);
        drop(f);
        assert_eq!(r, DataMigration::Copied { old_kept: true });
        assert_seeded(&new);
        // The file that could not be deleted stays behind (and is in the
        // new folder as well).
        assert!(old.join("metrics.jsonl").is_file());
        let _ = std::fs::remove_dir_all(&d);
    }
}
