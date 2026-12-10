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
    crate::ui::run(|| crate::install::unless_xaml_failed(crate::ui::home::open));
}

pub fn open_settings() {
    crate::ui::run(|| crate::install::unless_xaml_failed(crate::ui::home::open_settings));
}

pub fn open_file(p: &Path) {
    crate::ui::editor::open_path(p);
}

// No caller since the overlay's TextExtract outcome went away; kept for the editor.
#[allow(dead_code)]
pub fn open_frame(f: Frame, p: Option<&Path>) {
    crate::ui::editor::open_frame(f, p.map(Path::to_path_buf));
}

pub fn theme_changed() {
    crate::ui::theme_changed();
}
