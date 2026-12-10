//! Icon glyphs from the Segoe Fluent Icons font that ships with Windows 11.
//! The font is used by name at runtime and never bundled. Code points are
//! the ones the original's own icon font uses where Segoe Fluent Icons has
//! the same symbol, otherwise the nearest Segoe Fluent glyph (checked
//! against the font's cmap; docs/decisions/overlay.md lists the choices).

use crate::overlay::layout::Id;
use gravesnip_core::uri::Mode;
use std::sync::OnceLock;

pub fn font_family() -> &'static str {
    static F: OnceLock<&'static str> = OnceLock::new();
    F.get_or_init(|| {
        let fonts = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())
            + "\\Fonts\\SegoeIcons.ttf";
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
pub const FULLSCREEN: &str = "\u{E9A6}";
pub const CLOSE: &str = "\u{E711}";
pub const CHEVRON_DOWN: &str = "\u{E70D}";
/// ChevronDownSmall, the 8 px chevron on the mic dropdown button.
pub const CHEVRON_DOWN_SMALL: &str = "\u{E96E}";
pub const QUICK_MARKUP: &str = "\u{E8B9}";
pub const EYEDROPPER: &str = "\u{EF3C}";
pub const TEXT_EXTRACT: &str = "\u{F683}";
/// Text tool: the original's TextGlyph F1B2 is not in Segoe Fluent Icons;
/// E8D2 (Font, a capital A) is the nearest.
pub const TEXT: &str = "\u{E8D2}";
pub const BOLD: &str = "\u{E8DD}";
pub const ITALIC: &str = "\u{E8DB}";
pub const UNDERLINE: &str = "\u{E8DC}";
pub const ALIGN_LEFT: &str = "\u{E8E4}";
pub const ALIGN_CENTER: &str = "\u{E8E3}";
pub const ALIGN_RIGHT: &str = "\u{E8E2}";
pub const FONT_COLOR: &str = "\u{E8D3}";
/// Text highlight: the original's F1C1 is missing; the highlighter E7E6.
pub const TEXT_HIGHLIGHT: &str = "\u{E7E6}";
pub const BACK: &str = "\u{E72B}";
pub const COPY: &str = "\u{E8C8}";
pub const MORE: &str = "\u{E712}";
pub const SHARE: &str = "\u{E72D}";
pub const PEN: &str = "\u{E76D}";
pub const HIGHLIGHTER: &str = "\u{E7E6}";
pub const STROKE_ERASER: &str = "\u{ED60}";
pub const SHAPES: &str = "\u{F5ED}";
pub const SQUARE: &str = "\u{E739}";
pub const OVAL: &str = "\u{EA3A}";
pub const LINE: &str = "\u{E738}";
pub const ARROW: &str = "\u{EA4F}";
pub const UNDO: &str = "\u{E7A7}";
pub const REDO: &str = "\u{E7A6}";
pub const DELETE: &str = "\u{E74D}";
/// RecordGlyph E7C8 in the original's font; same code point here.
pub const RECORD: &str = "\u{E7C8}";
pub const MIC_ON: &str = "\u{E720}";
pub const MIC_OFF: &str = "\u{F781}";
/// SystemAudioOnGlyph E7F3 (a screen with a speaker in Segoe Fluent).
pub const SYSTEM_AUDIO_ON: &str = "\u{E7F3}";
/// SystemAudioOffGlyph is E9E4 in the original's font, which Segoe Fluent
/// Icons lacks; Mute (E74F) is the nearest.
pub const SYSTEM_AUDIO_OFF: &str = "\u{E74F}";
pub const SAVE: &str = "\u{E74E}";
pub const CHECK: &str = "\u{E73E}";
/// RadioMenuFlyoutItem's checked mark (WinUI 2.8 RadioBullet).
pub const RADIO_BULLET: &str = "\u{E915}";
pub const INFO: &str = "\u{E946}";
pub const ERROR: &str = "\u{E783}";

pub fn for_mode(m: Mode) -> &'static str {
    match m {
        Mode::Rectangle | Mode::RectangleRecord => RECTANGLE,
        Mode::Freeform => FREEFORM,
        Mode::Window => WINDOW,
        Mode::Fullscreen => FULLSCREEN,
    }
}

/// Glyph of a bar item; the mode dropdown shows the current mode instead.
pub fn for_id(id: Id) -> &'static str {
    match id {
        Id::KindSwitch | Id::Separator | Id::ModeDrop | Id::Format | Id::Capture | Id::RecTimer => {
            ""
        }
        Id::RecStart => RECORD,
        Id::RecMic => MIC_ON,
        Id::RecSystem => SYSTEM_AUDIO_ON,
        Id::RecCancel => CLOSE,
        Id::QuickMarkup => QUICK_MARKUP,
        Id::ColorPicker => EYEDROPPER,
        Id::TextExtractor => TEXT_EXTRACT,
        Id::Close | Id::Cancel => CLOSE,
        Id::Back => BACK,
        Id::CopyAll => COPY,
        Id::Options => MORE,
        Id::CaptureMenu => CHEVRON_DOWN,
        Id::Share => SHARE,
        Id::Text => TEXT,
        Id::FontFamily | Id::FontSize => "",
        Id::Bold => BOLD,
        Id::Italic => ITALIC,
        Id::Underline => UNDERLINE,
        Id::Align => ALIGN_LEFT,
        Id::TextColor => FONT_COLOR,
        Id::TextBg => TEXT_HIGHLIGHT,
        Id::Pen => PEN,
        Id::Highlighter => HIGHLIGHTER,
        Id::Eraser => STROKE_ERASER,
        Id::Shapes => SHAPES,
        Id::Undo => UNDO,
        Id::Redo => REDO,
        Id::Delete => DELETE,
    }
}

#[cfg(test)]
const ALL: [&str; 46] = [
    RECORD,
    MIC_ON,
    MIC_OFF,
    SYSTEM_AUDIO_ON,
    SYSTEM_AUDIO_OFF,
    CAMERA,
    VIDEO,
    RECTANGLE,
    FREEFORM,
    WINDOW,
    FULLSCREEN,
    CLOSE,
    CHEVRON_DOWN,
    CHEVRON_DOWN_SMALL,
    QUICK_MARKUP,
    EYEDROPPER,
    TEXT_EXTRACT,
    TEXT,
    BOLD,
    ITALIC,
    UNDERLINE,
    ALIGN_LEFT,
    ALIGN_CENTER,
    ALIGN_RIGHT,
    FONT_COLOR,
    TEXT_HIGHLIGHT,
    BACK,
    COPY,
    MORE,
    SHARE,
    PEN,
    HIGHLIGHTER,
    STROKE_ERASER,
    SHAPES,
    SQUARE,
    OVAL,
    LINE,
    ARROW,
    UNDO,
    REDO,
    DELETE,
    SAVE,
    CHECK,
    RADIO_BULLET,
    INFO,
    ERROR,
];

#[cfg(test)]
mod tests {
    /// Every glyph we use must exist in the installed icon font, or it
    /// renders as an empty box.
    #[test]
    fn glyphs_exist_in_font() {
        use windows::core::w;
        use windows::Win32::Graphics::DirectWrite::*;
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            let mut fonts = None;
            dw.GetSystemFontCollection(&mut fonts, false).unwrap();
            let fonts = fonts.unwrap();
            let (mut i, mut found) = (0u32, windows::core::BOOL(0));
            fonts
                .FindFamilyName(w!("Segoe Fluent Icons"), &mut i, &mut found)
                .unwrap();
            if !found.as_bool() {
                return; // Windows 10 without the font: nothing to check.
            }
            let font = fonts
                .GetFontFamily(i)
                .unwrap()
                .GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )
                .unwrap();
            for g in super::ALL {
                let cp = g.chars().next().unwrap() as u32;
                assert!(
                    font.HasCharacter(cp).unwrap().as_bool(),
                    "U+{cp:04X} missing from Segoe Fluent Icons"
                );
            }
        }
    }
}
