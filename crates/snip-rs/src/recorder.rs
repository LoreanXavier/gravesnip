//! Screen recording: engine in `rec/engine.rs`, audio in `rec/audio.rs`,
//! countdown and control bar in `rec/ui.rs`, GIF export in `rec/gif.rs`,
//! the unattended test in `rec/testpat.rs`.

#[path = "rec/audio.rs"]
mod audio;
#[path = "rec/engine.rs"]
mod engine;
#[path = "rec/gif.rs"]
mod gif;
#[path = "rec/testpat.rs"]
mod testpat;
#[path = "rec/ui.rs"]
mod ui;

#[allow(unused_imports)]
pub use audio::list_mics;
#[allow(unused_imports)]
pub use engine::{encoder_report, encoders_available, EncoderInfo, Recording, StartInfo, Stats};
#[allow(unused_imports)]
pub use gif::export_gif;

use crate::capture::Monitor;
use snip_core::geometry::Rect;

/// Called by the app when the user picked a region to record: countdown,
/// then recording with the control bar. Returns immediately.
pub fn start(rect: Rect, monitor: Monitor, api: Option<(Option<String>, String)>) {
    crate::metrics::event("recording_requested", &[]);
    ui::begin(rect, monitor, api);
}

/// Hidden CLI `--test-record <seconds> <out.mp4> [codec] [fps] [resolution]`.
pub fn test_record(args: &[String]) -> i32 {
    testpat::run(args)
}
