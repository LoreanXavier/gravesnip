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
    data_dir: Option<PathBuf>,
}

impl Env {
    fn new(name: &str) -> Env {
        let id = std::process::id();
        let root = std::env::temp_dir().join(format!("gravesnip-install-it-{name}-{id}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Env {
            root,
            key: format!("Software\\gravesnip-test\\it-{name}-{id}"),
            instance: format!("install-it-{name}-{id}"),
            data_dir: None,
        }
    }

    fn run(&self, exe: &Path, args: &[&str]) -> i32 {
        let mut c = Command::new(exe);
        if let Some(d) = &self.data_dir {
            c.env("GRAVESNIP_DATA_DIR", d);
        }
        c.args(args)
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
    let e = Env::new("roundtrip");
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

/// `reg add` under the test key.
fn reg_add(e: &Env, path: &str, value: Option<&str>, data: &str) {
    let mut c = Command::new("reg");
    c.arg("add").arg(format!("HKCU\\{}\\{path}", e.key));
    match value {
        Some(v) => c.args(["/v", v]),
        None => c.arg("/ve"),
    };
    let ok = c.args(["/t", "REG_SZ", "/d", data, "/f"]).output().unwrap();
    assert!(ok.status.success(), "reg add {path}");
}

/// Upgrade from the old name (snip-rs): `--install` with a data folder
/// override moves the old data folder next to it, replaces the old handler
/// registration with ours except the ProgID the user's choice names (kept
/// as an alias that opens gravesnip), and leaves foreign keys alone.
#[test]
fn install_migrates_the_old_name() {
    let mut e = Env::new("legacy");
    let new_data = e.root.join("profile").join("gravesnip");
    let old_data = e.root.join("profile").join("snip-rs");
    e.data_dir = Some(new_data.clone());
    std::fs::create_dir_all(old_data.join("temp")).unwrap();
    std::fs::write(
        old_data.join("settings.json"),
        r#"{"start_at_login":false}"#,
    )
    .unwrap();
    std::fs::write(old_data.join("overlay.json"), "{}").unwrap();
    std::fs::write(old_data.join("metrics.jsonl"), "{}\n").unwrap();
    std::fs::write(old_data.join("temp").join("a.png"), b"x").unwrap();

    let old_exe = r"C:\old\snip-rs.exe";
    for id in [
        "snip-rs.screenclip",
        "snip-rs.screensketch",
        "snip-rs.image",
    ] {
        let base = format!("Software\\Classes\\{id}");
        reg_add(
            &e,
            &format!("{base}\\shell\\open\\command"),
            None,
            &format!("\"{old_exe}\" \"%1\""),
        );
        reg_add(
            &e,
            &format!("{base}\\Application"),
            Some("AppUserModelID"),
            "LoreanXavier.snip-rs",
        );
    }
    let caps = "Software\\LoreanXavier\\snip-rs\\Capabilities";
    reg_add(&e, caps, Some("ApplicationName"), "snip-rs");
    reg_add(
        &e,
        "Software\\RegisteredApplications",
        Some("snip-rs"),
        caps,
    );
    let run = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    reg_add(
        &e,
        run,
        Some("snip-rs"),
        &format!("\"{old_exe}\" --background"),
    );
    reg_add(
        &e,
        "Software\\Classes\\ms-screenclip",
        Some("URL Protocol"),
        "",
    );
    // The user's choice in effect names the old ProgID (only read).
    let latest = "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\ms-screenclip\\UserChoiceLatest";
    let latest_id = format!("{latest}\\ProgId");
    reg_add(&e, latest, Some("Hash"), "def=");
    reg_add(&e, &latest_id, Some("ProgId"), "snip-rs.screenclip");

    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));
    assert_eq!(e.run(&built, &["--install", "--quiet"]), 0, "install");

    // Data: everything is in the new folder; the settings came along
    // (start_at_login=false means no Run entry for us).
    assert_eq!(
        std::fs::read_to_string(new_data.join("settings.json")).unwrap(),
        r#"{"start_at_login":false}"#
    );
    assert!(new_data.join("overlay.json").is_file());
    assert!(new_data.join("metrics.jsonl").is_file());
    assert!(new_data.join("temp").join("a.png").is_file());
    assert!(new_data.join("migration.log").is_file());
    assert_eq!(e.reg(run, Some("gravesnip")), None);

    // Registration: the chosen old ProgID stays as an alias that opens the
    // installed exe; the other old keys are gone; ours are there too.
    let exe_s = e.installed().display().to_string();
    let open = format!("\"{exe_s}\" \"%1\"");
    let alias_cmd = "Software\\Classes\\snip-rs.screenclip\\shell\\open\\command";
    assert_eq!(e.reg(alias_cmd, None), Some(open.clone()));
    for id in ["snip-rs.screensketch", "snip-rs.image"] {
        let cmd = format!("Software\\Classes\\{id}\\shell\\open\\command");
        assert_eq!(e.reg(&cmd, None), None, "{id}");
    }
    assert_eq!(e.reg(caps, Some("ApplicationName")), None);
    assert_eq!(
        e.reg("Software\\RegisteredApplications", Some("snip-rs")),
        None
    );
    assert_eq!(e.reg(run, Some("snip-rs")), None);
    assert_eq!(e.reg(CLIP_CMD, None), Some(open));
    let assoc = "Software\\LoreanXavier\\gravesnip\\Capabilities\\URLAssociations";
    assert_eq!(
        e.reg(assoc, Some("ms-screenclip")).as_deref(),
        Some("snip-rs.screenclip")
    );
    assert_eq!(
        e.reg(&latest_id, Some("ProgId")).as_deref(),
        Some("snip-rs.screenclip")
    );
    assert_eq!(e.reg(latest, Some("Hash")).as_deref(), Some("def="));
    // Not ours, so still there.
    assert_eq!(
        e.reg("Software\\Classes\\ms-screenclip", Some("URL Protocol"))
            .as_deref(),
        Some("")
    );

    assert_eq!(e.run(&e.installed(), &["--uninstall", "--quiet"]), 0);
    let dir = e.installed().parent().unwrap().to_path_buf();
    assert!(e.wait_gone(&dir, 30));
    // Uninstall takes the alias with it; the user's choice is left alone.
    assert_eq!(e.reg(alias_cmd, None), None);
    assert_eq!(
        e.reg(&latest_id, Some("ProgId")).as_deref(),
        Some("snip-rs.screenclip")
    );
}
