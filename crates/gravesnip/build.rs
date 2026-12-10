use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=pri");
    embed_resource::compile("res/gravesnip.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();

    // resources.pri next to the exe: required for system XAML to resolve
    // ms-appx:// resources of the WinUI 2.8 framework in an unpackaged process.
    // It is also built into OUT_DIR so the exe can carry it for `--install`
    // (empty there if makepri is missing; the installer then skips it).
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let embedded = out.join("resources.pri");
    let _ = std::fs::write(&embedded, b"");
    let Some(makepri) = find_makepri() else {
        println!("cargo:warning=makepri.exe not found; the XAML windows will not load until resources.pri is generated");
        return;
    };
    let status = std::process::Command::new(makepri)
        .current_dir(dir.join("pri"))
        .args([
            "new",
            "/pr",
            "res",
            "/cf",
            "priconfig.xml",
            "/in",
            "gravesnip",
            "/o",
            "/of",
        ])
        .arg(&embedded)
        .stdout(std::process::Stdio::null())
        .status();
    if !matches!(status, Ok(s) if s.success()) {
        println!("cargo:warning=makepri failed");
        let _ = std::fs::write(&embedded, b"");
        return;
    }
    if let Some(exe_dir) = out.ancestors().find(|p| out.starts_with(p.join("build"))) {
        let _ = std::fs::copy(&embedded, exe_dir.join("resources.pri"));
    }
}

fn find_makepri() -> Option<PathBuf> {
    let base = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut v: Vec<PathBuf> = std::fs::read_dir(&base)
        .ok()?
        .flatten()
        .map(|e| e.path().join("x64").join("makepri.exe"))
        .filter(|p| p.exists())
        .collect();
    v.sort();
    v.pop()
}
