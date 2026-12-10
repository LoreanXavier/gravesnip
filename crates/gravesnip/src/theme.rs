//! System theme and accent color, read from the same places the shell uses.

use windows::core::w;
use windows::Win32::System::Registry::*;

fn read_dword(key: windows::core::PCWSTR, name: windows::core::PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut n = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as _),
            Some(&mut n),
        )
    };
    r.is_ok().then_some(v)
}

/// App theme from settings, falling back to the system "apps" theme.
pub fn is_dark() -> bool {
    match crate::app::theme_override() {
        Some(d) => d,
        None => {
            read_dword(
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
            ) == Some(0)
        }
    }
}

/// Accent color as 0xRRGGBB. The DWM value is stored as 0xAABBGGRR.
pub fn accent() -> u32 {
    let v = read_dword(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor"))
        .unwrap_or(0xFFD47800);
    let (r, g, b) = (v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF);
    (r << 16) | (g << 8) | b
}
