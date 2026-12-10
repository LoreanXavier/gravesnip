//! `snip-rs --diagnose`: handler status, versions and recent timings, so a
//! bug report has what we need. Prints to a console if there is one,
//! otherwise to diagnose.txt next to the settings.

use crate::registration;
use std::fmt::Write;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

pub fn run() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut s = String::new();
    let _ = writeln!(s, "snip-rs {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(
        s,
        "exe: {}",
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    );
    let v = windows_version();
    let _ = writeln!(s, "windows: {v}");
    for p in ["ms-screenclip", "ms-screensketch"] {
        let _ = writeln!(
            s,
            "handler {p}: {}",
            registration::current_handler(p).unwrap_or_else(|| "none".into())
        );
    }
    let _ = writeln!(
        s,
        "default handler is snip-rs: {}",
        registration::is_default_handler()
    );
    let _ = writeln!(s, "start at login: {}", registration::starts_at_login());
    let _ = writeln!(
        s,
        "resident running: {}",
        crate::instance::try_acquire().is_none()
    );
    let ms = crate::capture::monitors();
    for m in &ms {
        let _ = writeln!(
            s,
            "monitor {}: {:?} dpi {} primary {}",
            m.name, m.rect, m.dpi, m.primary
        );
    }
    let metrics = crate::app::local_app_data()
        .join("snip-rs")
        .join("metrics.jsonl");
    if let Ok(t) = std::fs::read_to_string(&metrics) {
        let _ = writeln!(s, "recent timings:");
        for l in t
            .lines()
            .rev()
            .take(20)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            let _ = writeln!(s, "  {l}");
        }
    }
    let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok();
    if attached {
        print!("{s}");
    } else {
        let p = crate::app::local_app_data()
            .join("snip-rs")
            .join("diagnose.txt");
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(&p, &s);
    }
}

fn windows_version() -> String {
    registration::read_str(
        windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        Some("DisplayVersion"),
    )
    .unwrap_or_default()
}

/// Times each capture backend on all monitors (10 runs, median).
pub fn bench_capture() {
    use crate::capture::{Backend, Capturer};
    let ms = crate::capture::monitors();
    let mut c = Capturer::new().expect("d3d");
    let mut out = String::new();
    for b in [Backend::Wgc, Backend::Dxgi, Backend::Gdi] {
        let mut t: Vec<f64> = (0..10)
            .map(|_| {
                let s = std::time::Instant::now();
                let f = c.capture_all(&ms, Some(b));
                std::hint::black_box(f);
                s.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        t.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let _ = writeln!(
            out,
            "{b:?}: median {:.2} ms, min {:.2} ms, max {:.2} ms (backend used: {:?})",
            t[5], t[0], t[9], c.last_backend
        );
    }
    let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok();
    if attached {
        print!("{out}");
    }
    let p = crate::app::local_app_data()
        .join("snip-rs")
        .join("bench-capture.txt");
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let _ = std::fs::write(&p, &out);
}
