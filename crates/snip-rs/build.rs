use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=pri");
    embed_resource::compile("res/snip-rs.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();

    // resources.pri next to the exe: required for system XAML to resolve
    // ms-appx:// resources of the WinUI 2.8 framework in an unpackaged process.
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let Some(exe_dir) = out.ancestors().find(|p| out.starts_with(p.join("build"))) else {
        return;
    };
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
            "snip-rs",
            "/o",
            "/of",
        ])
        .arg(exe_dir.join("resources.pri"))
        .stdout(std::process::Stdio::null())
        .status();
    if !matches!(status, Ok(s) if s.success()) {
        println!("cargo:warning=makepri failed");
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
