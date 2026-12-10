//! Entry points for the XAML windows. Everything here may be called from
//! any thread; the work happens on the XAML thread (see `ui`).

use crate::capture::Frame;
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::MSG;

pub fn register_class() {}

/// The resident thread has no XAML; nothing to pre-translate there.
pub fn pre_translate(_m: &MSG) -> bool {
    false
}

pub fn open_home() {
    crate::ui::run(crate::ui::home::open);
}

pub fn open_settings() {
    crate::ui::run(crate::ui::home::open_settings);
}

pub fn open_file(p: &Path) {
    // The editor canvas lands with the editor module; until then the main
    // window opens so the request is not lost.
    let _ = p;
    open_home();
}

pub fn open_frame(_f: Frame, _p: Option<&Path>) {
    open_home();
}

pub fn theme_changed() {
    crate::ui::theme_changed();
}
