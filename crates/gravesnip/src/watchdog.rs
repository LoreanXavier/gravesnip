//! Guarantees the screen is never left dimmed. If the UI thread stops
//! answering while the overlay is up, the process restarts itself: the
//! overlay windows die with it and a fresh resident takes over.

use crate::app::{HEARTBEAT, OVERLAY_OPEN};
use std::sync::atomic::Ordering;

pub fn start() {
    std::thread::Builder::new()
        .name("gravesnip watchdog".into())
        .spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if !OVERLAY_OPEN.load(Ordering::SeqCst) {
                continue;
            }
            let beat = HEARTBEAT.load(Ordering::Relaxed);
            if beat != 0 && crate::metrics::now_ms().saturating_sub(beat) > 4000 {
                crate::metrics::event("watchdog_restart", &[]);
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe)
                        .arg("--background")
                        .arg("--after-watchdog")
                        .spawn();
                }
                std::process::exit(3);
            }
        })
        .expect("watchdog thread");
}
