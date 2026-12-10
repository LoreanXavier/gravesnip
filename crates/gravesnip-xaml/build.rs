//! Generates bindings for system XAML and WinUI 2.8 into OUT_DIR.
//!
//! Windows.UI.Xaml metadata ships with windows-bindgen. Microsoft.UI.Xaml
//! metadata is read from, in order:
//!   1. the GRAVESNIP_MUX_WINMD environment variable,
//!   2. the installed Microsoft.UI.Xaml.2.8 framework package,
//!   3. a Microsoft.UI.Xaml 2.8 NuGet package in the NuGet cache (CI).
//!
//! WinUI 2 is MIT licensed; nothing from it is committed to this repository.

use std::path::{Path, PathBuf};

fn find_winmd() -> PathBuf {
    if let Ok(p) = std::env::var("GRAVESNIP_MUX_WINMD") {
        return PathBuf::from(p);
    }
    let mut found: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir("C:\\Program Files\\WindowsApps") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("Microsoft.UI.Xaml.2.8_") && n.contains("_x64__") {
                let p = e.path().join("Microsoft.UI.Xaml.winmd");
                if p.exists() {
                    found.push(p);
                }
            }
        }
    }
    // Listing WindowsApps is not allowed for normal users; ask the package
    // manager for the install folder instead.
    if found.is_empty() {
        let o = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "(Get-AppxPackage Microsoft.UI.Xaml.2.8 | Where-Object Architecture -eq 'X64' | Sort-Object Version | Select-Object -Last 1).InstallLocation"])
            .output();
        if let Ok(o) = o {
            let dir = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let p = Path::new(&dir).join("Microsoft.UI.Xaml.winmd");
            if !dir.is_empty() && p.exists() {
                found.push(p);
            }
        }
    }
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let nuget = Path::new(&home).join(".nuget\\packages\\microsoft.ui.xaml");
    if let Ok(rd) = std::fs::read_dir(&nuget) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("2.8") {
                for sub in [
                    "lib\\uap10.0\\Microsoft.UI.Xaml.winmd",
                    "lib\\uap10.0.17763\\Microsoft.UI.Xaml.winmd",
                ] {
                    let p = e.path().join(sub);
                    if p.exists() {
                        found.push(p);
                    }
                }
            }
        }
    }
    found.sort();
    found.pop().expect("Microsoft.UI.Xaml.winmd not found: install the Microsoft.UI.Xaml 2.8 NuGet package or set GRAVESNIP_MUX_WINMD")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=filters.txt");
    println!("cargo:rerun-if-env-changed=GRAVESNIP_MUX_WINMD");
    let winmd = find_winmd();
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("bindings.rs");
    windows_bindgen::builder()
        .input_default()
        .input(&winmd)
        .filter_file("filters.txt")
        .implement("Windows.UI.Xaml.Markup.IXamlMetadataProvider")
        .compose("Windows.UI.Xaml.Application")
        .output(&out)
        .write();
}
