//! Setup decisions that need no Win32: which file names start setup, what
//! to start after an install, exit codes, the names of files set aside
//! during an update. The installer itself is `gravesnip::install`.

/// Exit codes of `--install` / `--uninstall`, also declared in the winget
/// manifest (ExpectedReturnCodes).
pub mod exit {
    pub const OK: i32 = 0;
    /// Failed; an update was rolled back to the previous files.
    pub const FAILED: i32 = 1;
    /// The running gravesnip is recording or has unsaved work, so it was
    /// not stopped and nothing was changed (winget: packageInUse).
    pub const BUSY: i32 = 2;
    /// A newer version is installed; pass `--force` to go back
    /// (winget: downgrade).
    pub const DOWNGRADE: i32 = 3;
    /// Another setup is running (winget: installInProgress).
    pub const SETUP_RUNNING: i32 = 4;
}

/// Whether an exe started without arguments is the setup: its stem is
/// `setup` or ends in `-setup`, also with the suffix a browser adds to a
/// second download of the same file (`-setup (1)`, `-setup(2)`, `-setup[3]`).
pub fn is_setup_stem(stem: &str) -> bool {
    let s = stem.trim().to_ascii_lowercase();
    let s = strip_copy_suffix(&s);
    s == "setup" || s.ends_with("-setup")
}

/// `name (1)` / `name(1)` / `name[1]` -> `name`.
fn strip_copy_suffix(s: &str) -> &str {
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some(body) = s.strip_suffix(close) {
            if let Some(i) = body.rfind(open) {
                let n = &body[i + 1..];
                if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                    return body[..i].trim_end();
                }
            }
        }
    }
    s
}

/// What setup starts once the files are in place.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum After {
    Nothing,
    /// The resident, nothing shown (as at sign-in).
    Background,
    /// The resident plus the "set up" window with the one-click default.
    SetupDone,
}

impl After {
    pub fn arg(self) -> Option<&'static str> {
        match self {
            After::Nothing => None,
            After::Background => Some("--background"),
            After::SetupDone => Some("--setup-done"),
        }
    }
}

/// An interactive setup always ends in the "set up" window. A quiet one
/// (winget) shows nothing, but brings the resident back if one was
/// running before, or if it would start at sign-in anyway.
pub fn after_install(quiet: bool, was_running: bool, start_at_login: bool) -> After {
    if !quiet {
        After::SetupDone
    } else if was_running || start_at_login {
        After::Background
    } else {
        After::Nothing
    }
}

/// `<file>.old<n>`: a file set aside during an update, deleted afterwards.
pub fn aside_name(file: &str, n: u32) -> String {
    format!("{file}.old{n}")
}

/// Whether `name` is `<file>.old<n>` for one of `files`.
pub fn is_aside_of(name: &str, files: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    files.iter().any(|f| {
        lower
            .strip_prefix(&format!("{}.old", f.to_ascii_lowercase()))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_names() {
        for s in [
            "gravesnip-1.0.0-x64-setup",
            "GRAVESNIP-1.0.0-X64-SETUP",
            "setup",
            "gravesnip-1.0.0-x64-setup (1)",
            "gravesnip-1.0.0-x64-setup(1)",
            "gravesnip-1.0.0-x64-setup (12)",
            "gravesnip-1.0.0-x64-setup[2]",
        ] {
            assert!(is_setup_stem(s), "{s}");
        }
        for s in [
            "gravesnip",
            "setup-gravesnip",
            "gravesnip-setup-notes",
            "gravesnip-1.0.0-x64-setup (a)",
            "gravesnip-1.0.0-x64-setup ()",
            "gravesnip (1)",
        ] {
            assert!(!is_setup_stem(s), "{s}");
        }
    }

    #[test]
    fn what_starts_after_install() {
        assert_eq!(after_install(false, false, false), After::SetupDone);
        assert_eq!(after_install(false, true, true), After::SetupDone);
        assert_eq!(after_install(true, true, false), After::Background);
        assert_eq!(after_install(true, false, true), After::Background);
        assert_eq!(after_install(true, false, false), After::Nothing);
        assert_eq!(After::Nothing.arg(), None);
        assert_eq!(After::Background.arg(), Some("--background"));
    }

    #[test]
    fn aside_names() {
        let files = ["gravesnip.exe", "resources.pri", "app.png"];
        assert_eq!(aside_name("gravesnip.exe", 3), "gravesnip.exe.old3");
        assert!(is_aside_of("gravesnip.exe.old0", &files));
        assert!(is_aside_of("RESOURCES.PRI.OLD12", &files));
        assert!(!is_aside_of("gravesnip.exe", &files));
        assert!(!is_aside_of("gravesnip.exe.old", &files));
        assert!(!is_aside_of("gravesnip.exe.oldx", &files));
        assert!(!is_aside_of("settings.json.old1", &files));
    }
}
