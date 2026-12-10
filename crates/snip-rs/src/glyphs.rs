//! Icon glyphs from the Segoe Fluent Icons font that ships with Windows 11.
//! The font is used by name at runtime and never bundled.

use crate::overlay::Tool;
use snip_core::uri::Mode;
use std::sync::OnceLock;

pub fn font_family() -> &'static str {
    static F: OnceLock<&'static str> = OnceLock::new();
    F.get_or_init(|| {
        let fonts = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\SegoeIcons.ttf";
        if std::path::Path::new(&fonts).exists() {
            "Segoe Fluent Icons"
        } else {
            "Segoe MDL2 Assets"
        }
    })
}

pub const CAMERA: &str = "\u{E722}";
pub const VIDEO: &str = "\u{E714}";
pub const RECTANGLE: &str = "\u{F407}";
pub const FREEFORM: &str = "\u{F408}";
pub const WINDOW: &str = "\u{F7ED}";
pub const FULLSCREEN: &str = "\u{E740}";
pub const CLOSE: &str = "\u{E711}";

pub fn for_tool(t: Tool) -> &'static str {
    match t {
        Tool::KindSnip => CAMERA,
        Tool::KindRecord => VIDEO,
        Tool::Mode(Mode::Rectangle) | Tool::Mode(Mode::RectangleRecord) => RECTANGLE,
        Tool::Mode(Mode::Freeform) => FREEFORM,
        Tool::Mode(Mode::Window) => WINDOW,
        Tool::Mode(Mode::Fullscreen) => FULLSCREEN,
        Tool::Close => CLOSE,
    }
}
