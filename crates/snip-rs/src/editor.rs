//! Editor and settings windows. Filled in once the UI stack spike decides.

use crate::capture::Frame;
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::MSG;

pub fn register_class() {}
pub fn pre_translate(_m: &MSG) -> bool {
    false
}
pub fn open_home() {}
pub fn open_settings() {}
pub fn open_file(_p: &Path) {}
pub fn open_frame(_f: Frame, _p: Option<&Path>) {}
pub fn theme_changed() {}
