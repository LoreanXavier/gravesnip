//! Screen recording. Filled in by the recording pipeline.

use crate::capture::Monitor;
use snip_core::geometry::Rect;

pub fn start(_rect: Rect, _monitor: Monitor, _api: Option<(Option<String>, String)>) {
    crate::metrics::event("recording_requested", &[]);
}
