//! Runs the built exe as a user would: `--install --quiet`, then the
//! installed copy's `--uninstall --quiet`, which has to delete its own
//! folder after it exits. Everything goes to a temp root and a test
//! registry key; the user's profile, HKCU and running gravesnip are not
//! touched (GRAVESNIP_INSTANCE gives this run its own pipe and mutex).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

struct Env {
    root: PathBuf,
    key: String,
    instance: String,
}

impl Env {
    fn new() -> Env {
        let id = std::process::id();
        let root = std::env::temp_dir().join(format!("gravesnip-install-it-{id}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Env {
            root,
            key: format!("Software\\gravesnip-test\\it-{id}"),
            instance: format!("install-it-{id}"),
        }
    }

    fn run(&self, exe: &Path, args: &[&str]) -> i32 {
        Command::new(exe)
            .args(args)
            .env("GRAVESNIP_INSTALL_ROOT", &self.root)
            .env("GRAVESNIP_REG_ROOT", &self.key)
            .env("GRAVESNIP_INSTANCE", &self.instance)
            .status()
            .expect("run gravesnip")
            .code()
            .unwrap_or(-1)
    }

    fn installed(&self) -> PathBuf {
        self.root
            .join("Programs")
            .join("gravesnip")
            .join("gravesnip.exe")
    }

    fn shortcut(&self) -> PathBuf {
        self.root
            .join("Start Menu")
            .join("Programs")
            .join("gravesnip.lnk")
    }

    fn settings(&self) -> PathBuf {
        self.root.join("gravesnip").join("settings.json")
    }

    /// `reg query` on the test key; None if the value or key is missing.
    fn reg(&self, path: &str, value: Option<&str>) -> Option<String> {
        let full = format!("HKCU\\{}\\{path}", self.key);
        let mut c = Command::new("reg");
        c.arg("query").arg(&full);
        match value {
            Some(v) => c.args(["/v", v]),
            None => c.arg("/ve"),
        };
        let o = c.output().ok()?;
        if !o.status.success() {
            return None;
        }
        let out = String::from_utf8_lossy(&o.stdout).to_string();
        out.lines()
            .find_map(|l| l.split_once("REG_SZ").map(|(_, v)| v.trim().to_string()))
            .or_else(|| {
                out.lines()
                    .find_map(|l| l.split_once("REG_DWORD").map(|(_, v)| v.trim().to_string()))
            })
    }

    fn wait_gone(&self, p: &Path, secs: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if !p.exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        !p.exists()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = Command::new("reg")
            .args(["delete", &format!("HKCU\\{}", self.key), "/f"])
            .output();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const UNINSTALL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\gravesnip";
const CLIP_CMD: &str = "Software\\Classes\\gravesnip.screenclip\\shell\\open\\command";

#[test]
fn install_then_self_uninstall_in_temp_root() {
    let e = Env::new();
    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));

    assert_eq!(e.run(&built, &["--install", "--quiet"]), 0, "install");
    let exe = e.installed();
    let dir = exe.parent().unwrap().to_path_buf();
    assert!(exe.is_file());
    assert!(dir.join("app.png").is_file());
    let pri_next_to_build = built.parent().unwrap().join("resources.pri");
    if pri_next_to_build.is_file() {
        assert!(dir.join("resources.pri").is_file(), "resources.pri");
    }
    assert!(e.shortcut().is_file(), "Start menu shortcut");
    let exe_s = exe.display().to_string();
    assert_eq!(e.reg(CLIP_CMD, None), Some(format!("\"{exe_s}\" \"%1\"")));
    assert_eq!(
        e.reg(UNINSTALL, Some("UninstallString")),
        Some(format!("\"{exe_s}\" --uninstall"))
    );
    assert_eq!(
        e.reg(UNINSTALL, Some("DisplayVersion")).as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(e.reg(UNINSTALL, Some("NoModify")).as_deref(), Some("0x1"));
    assert!(e.reg(UNINSTALL, Some("EstimatedSize")).is_some());
    assert!(e
        .reg(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            Some("gravesnip")
        )
        .is_some());

    // Running --install again from the installed copy only re-registers.
    assert_eq!(e.run(&exe, &["--install", "--quiet"]), 0, "reinstall");

    std::fs::create_dir_all(e.settings().parent().unwrap()).unwrap();
    std::fs::write(e.settings(), "{}").unwrap();

    // The installed exe removes its own folder via a helper after exiting.
    assert_eq!(e.run(&exe, &["--uninstall", "--quiet"]), 0, "uninstall");
    assert!(e.wait_gone(&dir, 30), "install folder still there");
    assert!(!e.shortcut().exists());
    assert_eq!(e.reg(UNINSTALL, Some("DisplayName")), None);
    assert_eq!(e.reg(CLIP_CMD, None), None);
    assert_eq!(
        e.reg(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            Some("gravesnip")
        ),
        None
    );
    assert!(e.settings().is_file(), "settings kept without --purge");

    // --purge removes the settings too.
    assert_eq!(e.run(&built, &["--install", "--quiet"]), 0, "install 2");
    assert_eq!(
        e.run(&e.installed(), &["--uninstall", "--quiet", "--purge"]),
        0
    );
    assert!(e.wait_gone(&dir, 30));
    assert!(!e.settings().parent().unwrap().exists(), "purged");
}
