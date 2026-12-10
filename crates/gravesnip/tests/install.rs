//! Runs the built exe as a user would: `--install --quiet`, then the
//! installed copy's `--uninstall --quiet`, which has to delete its own
//! folder after it exits. Everything goes to a temp root and a test
//! registry key; the user's profile, HKCU and running gravesnip are not
//! touched (GRAVESNIP_INSTANCE gives this run its own pipe and mutex).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// A test resident; killed if a test fails before it exits.
struct Resident(std::process::Child);

impl std::ops::Deref for Resident {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Resident {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for Resident {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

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

    fn cmd(&self, exe: &Path, args: &[&str]) -> Command {
        let mut c = Command::new(exe);
        if let Some(d) = &self.data_dir {
            c.env("GRAVESNIP_DATA_DIR", d);
        }
        c.args(args)
            .env("GRAVESNIP_INSTALL_ROOT", &self.root)
            .env("GRAVESNIP_REG_ROOT", &self.key)
            .env("GRAVESNIP_INSTANCE", &self.instance);
        c
    }

    fn run(&self, exe: &Path, args: &[&str]) -> i32 {
        self.cmd(exe, args)
            .status()
            .expect("run gravesnip")
            .code()
            .unwrap_or(-1)
    }

    /// A test resident of `exe` (own instance, data folder and no
    /// notifications, update check or clipboard use).
    fn resident(&self, exe: &Path, extra: &[(&str, &str)]) -> Resident {
        let mut c = self.cmd(exe, &["--background"]);
        c.env("GRAVESNIP_DATA_DIR", self.data())
            .env("GRAVESNIP_TEST_QUIET", "1")
            .env("GRAVESNIP_NO_UPDATE_CHECK", "1");
        for (k, v) in extra {
            c.env(k, v);
        }
        let child = Resident(c.spawn().expect("start resident"));
        // Up once its pipe is listed.
        let end = Instant::now() + Duration::from_secs(30);
        while Instant::now() < end && !self.pipe_up() {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(self.pipe_up(), "resident did not start");
        child
    }

    fn data(&self) -> PathBuf {
        self.data_dir
            .clone()
            .unwrap_or_else(|| self.root.join("gravesnip"))
    }

    /// Whether a resident of this instance serves its pipe.
    fn pipe_up(&self) -> bool {
        let tail = format!(".{}", self.instance);
        std::fs::read_dir(r"\\.\pipe\")
            .map(|d| {
                d.flatten()
                    .any(|e| e.file_name().to_string_lossy().ends_with(&tail))
            })
            .unwrap_or(false)
    }

    /// Stops this instance's resident, if any.
    fn quit(&self, exe: &Path) {
        if self.pipe_up() {
            let _ = self.cmd(exe, &["--quit"]).status();
        }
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
        // A resident setup started is not our child: ask it to quit.
        self.quit(Path::new(env!("CARGO_BIN_EXE_gravesnip")));
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end && self.pipe_up() {
            std::thread::sleep(Duration::from_millis(100));
        }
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

/// A copy of the built exe with different bytes (an appended overlay; the
/// PE still runs), standing in for the next version's setup.
fn next_version(e: &Env) -> PathBuf {
    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));
    let p = e
        .root
        .join("download")
        .join("gravesnip-9.9.9-x64-setup.exe");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let mut b = std::fs::read(&built).unwrap();
    b.extend_from_slice(b"next version overlay");
    std::fs::write(&p, b).unwrap();
    p
}

fn wait_exit(c: &mut Resident, secs: u64) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if c.try_wait().ok().flatten().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Every value under the test key, `reg query /s` style, with the size
/// estimate left out (it follows the exe's size).
fn reg_dump(e: &Env) -> Vec<String> {
    let o = Command::new("reg")
        .args(["query", &format!("HKCU\\{}", e.key), "/s"])
        .output()
        .unwrap();
    let mut v: Vec<String> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.is_empty() && !l.contains("EstimatedSize"))
        .collect();
    v.sort();
    v
}

/// The update path users and winget take: the next setup runs while the
/// installed copy is resident. Setup waits for that process to exit (not
/// only its mutex), swaps every file, leaves the registry byte for byte as
/// it was, and starts the resident again even under --quiet.
#[test]
fn update_over_a_running_resident_restarts_it_and_keeps_the_registry() {
    let mut e = Env::new("update");
    e.data_dir = Some(e.root.join("gravesnip"));
    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));
    assert_eq!(e.run(&built, &["--install", "--quiet"]), 0, "install");
    let before = reg_dump(&e);
    let mut resident = e.resident(&e.installed(), &[]);

    let next = next_version(&e);
    let code = e
        .cmd(&next, &["--install", "--quiet"])
        .env("GRAVESNIP_TEST_RESTART", "1")
        .env("GRAVESNIP_TEST_QUIET", "1")
        .env("GRAVESNIP_NO_UPDATE_CHECK", "1")
        .status()
        .unwrap()
        .code();
    assert_eq!(code, Some(0), "update");
    assert!(wait_exit(&mut resident, 5), "old resident still running");
    assert_eq!(
        std::fs::read(e.installed()).unwrap(),
        std::fs::read(&next).unwrap(),
        "new exe in place"
    );
    assert_eq!(reg_dump(&e), before, "registry changed across the update");
    let dir = e.installed().parent().unwrap().to_path_buf();
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|x| x.file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        names.iter().all(|n| !n.contains(".old") && n != ".new"),
        "{names:?}"
    );
    // Restarted in the background by setup.
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !e.pipe_up() {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(e.pipe_up(), "resident not restarted after a quiet update");
    let log = std::fs::read_to_string(e.data().join("install.log")).unwrap();
    assert!(log.contains("--background"), "{log}");

    e.quit(&e.installed());
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && e.pipe_up() {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(e.run(&e.installed(), &["--uninstall", "--quiet"]), 0);
    assert!(e.wait_gone(&dir, 30));
}

/// A resident that is recording or has unsaved work refuses to quit:
/// a quiet setup changes nothing and exits with 2 (winget: packageInUse).
#[test]
fn update_while_busy_changes_nothing() {
    let mut e = Env::new("busy");
    e.data_dir = Some(e.root.join("gravesnip"));
    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));
    assert_eq!(e.run(&built, &["--install", "--quiet"]), 0, "install");
    let mut resident = e.resident(&e.installed(), &[("GRAVESNIP_TEST_BUSY", "1")]);
    let next = next_version(&e);
    let t = Instant::now();
    assert_eq!(e.run(&next, &["--install", "--quiet"]), 2, "busy exit code");
    assert!(
        t.elapsed() < Duration::from_secs(10),
        "busy answer took {:?}",
        t.elapsed()
    );
    assert!(
        resident.try_wait().unwrap().is_none(),
        "resident was stopped"
    );
    assert_eq!(
        std::fs::read(e.installed()).unwrap(),
        std::fs::read(&built).unwrap(),
        "exe replaced while busy"
    );
    let _ = resident.kill();
    let _ = resident.wait();
    assert_eq!(e.run(&e.installed(), &["--uninstall", "--quiet"]), 0);
}

/// A failed update (the test hook fails it after the files were swapped)
/// puts the previous files back, returns 1 and brings the resident back.
#[test]
fn failed_update_rolls_back_and_restarts_the_old_copy() {
    let mut e = Env::new("rollback");
    e.data_dir = Some(e.root.join("gravesnip"));
    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));
    assert_eq!(e.run(&built, &["--install", "--quiet"]), 0, "install");
    let before = reg_dump(&e);
    let mut resident = e.resident(&e.installed(), &[]);
    let next = next_version(&e);
    let code = e
        .cmd(&next, &["--install", "--quiet"])
        .env("GRAVESNIP_TEST_FAIL_AT", "uninstall-entry")
        .env("GRAVESNIP_TEST_RESTART", "1")
        .env("GRAVESNIP_TEST_QUIET", "1")
        .env("GRAVESNIP_NO_UPDATE_CHECK", "1")
        .status()
        .unwrap()
        .code();
    assert_eq!(code, Some(1));
    assert!(wait_exit(&mut resident, 5));
    assert_eq!(
        std::fs::read(e.installed()).unwrap(),
        std::fs::read(&built).unwrap(),
        "old exe restored"
    );
    assert_eq!(reg_dump(&e), before);
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !e.pipe_up() {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(e.pipe_up(), "old copy not restarted after the rollback");
    e.quit(&e.installed());
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && e.pipe_up() {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(e.run(&e.installed(), &["--uninstall", "--quiet"]), 0);
}

/// The user's case: a dev (or portable) copy is registered, and the choice
/// in effect names a legacy alias that opens it. A real install takes the
/// alias over: it opens the installed copy from then on, the choice keys
/// are not touched (no re-pick), and the alias never names a missing exe
/// (it is repointed only after the installed exe is in place).
#[test]
fn install_takes_over_a_dev_copy_and_its_chosen_alias() {
    let e = Env::new("devcopy");
    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));
    let dev = e.root.join("dev").join("gravesnip.exe");
    std::fs::create_dir_all(dev.parent().unwrap()).unwrap();
    std::fs::copy(&built, &dev).unwrap();
    // The dev copy registered itself (--register honours the test root).
    let st = Command::new(&dev)
        .arg("--register")
        .env("GRAVESNIP_REG_ROOT", &e.key)
        .env("GRAVESNIP_INSTANCE", &e.instance)
        .status()
        .unwrap();
    assert!(st.success());
    let dev_open = format!("\"{}\" \"%1\"", dev.display());
    assert_eq!(e.reg(CLIP_CMD, None), Some(dev_open.clone()));
    // The alias as the user has it: ours (our AUMID), opening the dev copy.
    let alias = "Software\\Classes\\snip-rs.screenclip";
    reg_add(&e, alias, None, "URL:ms-screenclip (gravesnip)");
    reg_add(&e, alias, Some("URL Protocol"), "");
    reg_add(
        &e,
        &format!("{alias}\\Application"),
        Some("AppUserModelID"),
        "LoreanXavier.gravesnip",
    );
    reg_add(
        &e,
        &format!("{alias}\\shell\\open\\command"),
        None,
        &dev_open,
    );
    let latest = "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\ms-screenclip\\UserChoiceLatest";
    reg_add(&e, latest, Some("Hash"), "def=");
    reg_add(
        &e,
        &format!("{latest}\\ProgId"),
        Some("ProgId"),
        "snip-rs.screenclip",
    );

    assert_eq!(e.run(&built, &["--install", "--quiet"]), 0, "install");
    let open = format!("\"{}\" \"%1\"", e.installed().display());
    let alias_cmd = format!("{alias}\\shell\\open\\command");
    assert_eq!(e.reg(&alias_cmd, None), Some(open.clone()), "alias follows");
    assert_eq!(e.reg(CLIP_CMD, None), Some(open.clone()));
    assert_eq!(
        e.reg(
            "Software\\LoreanXavier\\gravesnip\\Capabilities\\URLAssociations",
            Some("ms-screenclip")
        )
        .as_deref(),
        Some("snip-rs.screenclip")
    );
    assert_eq!(
        e.reg(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            Some("gravesnip")
        ),
        Some(format!("\"{}\" --background", e.installed().display()))
    );
    // The choice is only read.
    assert_eq!(e.reg(latest, Some("Hash")).as_deref(), Some("def="));
    assert_eq!(
        e.reg(&format!("{latest}\\ProgId"), Some("ProgId"))
            .as_deref(),
        Some("snip-rs.screenclip")
    );
    assert!(e.reg(
        "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\ms-screenclip\\UserChoice",
        Some("ProgId")
    )
    .is_none());
    // The dev copy itself is left alone.
    assert_eq!(std::fs::read(&dev).unwrap(), std::fs::read(&built).unwrap());

    assert_eq!(e.run(&e.installed(), &["--uninstall", "--quiet"]), 0);
    assert!(e.wait_gone(e.installed().parent().unwrap(), 30));
}

/// A browser's second download of the setup still installs.
#[test]
fn second_download_name_installs() {
    let e = Env::new("dlname");
    let built = PathBuf::from(env!("CARGO_BIN_EXE_gravesnip"));
    let p = e
        .root
        .join("download")
        .join("gravesnip-9.9.9-x64-setup (1).exe");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::copy(&built, &p).unwrap();
    // Started without arguments, as from Downloads. Quiet comes from the
    // test root: nothing is started afterwards, and no dialog is shown
    // because nothing fails.
    assert_eq!(e.run(&p, &[]), 0);
    assert!(e.installed().is_file());
    assert_eq!(e.run(&e.installed(), &["--uninstall", "--quiet"]), 0);
    assert!(e.wait_gone(e.installed().parent().unwrap(), 30));
}
