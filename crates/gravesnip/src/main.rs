#![windows_subsystem = "windows"]
//! gravesnip: screen capture and recording for Windows.

mod app;
mod benchclip;
mod capture;
mod clipboard;
mod design;
mod diagnose;
mod dialogs;
mod editor;
mod glyphs;
mod imaging;
mod install;
mod instance;
mod legacy;
mod metrics;
mod ocr;
mod overlay;
mod recorder;
mod registration;
mod sharing;
mod strings;
mod theme;
mod toast;
mod ui;
mod update;
mod watchdog;

use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

fn main() {
    let t0 = metrics::qpc();
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| a != "--after-watchdog")
        .collect();
    if let Some(code) = install::from_args(&args) {
        std::process::exit(code);
    }
    let first = args.first().map(String::as_str).unwrap_or("");
    // These write to the data folder without starting the resident; move
    // the old name's folder over first so they do not create an empty one.
    if matches!(
        first,
        "--test-record" | "--diagnose" | "--bench-capture" | "--bench-clipboard"
    ) {
        app::migrate_legacy_data();
    }
    match first {
        "--test-record" => std::process::exit(recorder::test_record(&args[1..])),
        "--diagnose" => {
            diagnose::run();
            return;
        }
        "--bench-capture" => {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            diagnose::bench_capture();
            return;
        }
        "--bench-clipboard" => {
            std::process::exit(benchclip::run());
        }
        "--register" => {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let ok = registration::register().is_ok();
            std::process::exit(if ok { 0 } else { 1 });
        }
        "--unregister" => {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            // Stop a running resident first so nothing holds the exe.
            if instance::try_acquire().is_none() {
                let _ = instance::forward(&instance::Forwarded {
                    args: vec!["--quit".into()],
                    cwd: String::new(),
                    t0,
                });
            }
            registration::unregister();
            return;
        }
        _ => {}
    }
    let msg = instance::Forwarded {
        args,
        cwd: std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        t0,
    };
    match instance::try_acquire() {
        None => {
            // Let the resident take the foreground we were given.
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            let _ = instance::forward(&msg);
        }
        Some(lock) => {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            app::run(msg, lock);
        }
    }
}
