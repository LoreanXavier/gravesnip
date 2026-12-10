//! Overlay choices that persist between snips, like the original's
//! settings of the same names (IsLiveAnnotationMode, SelectedColorFormat,
//! AutoCopyTextEnabled, RemoveLineBreaksEnabled, PenBrushIndex, PenWidth,
//! HighlighterBrushIndex, HighlighterWidth). Kept in our own overlay.json so
//! the app settings file is untouched.

use super::color::Format;
use serde::{Deserialize, Serialize};

/// Pen colours offered in the colour flyout (0xRRGGBB). Our own pick of
/// common ink colours; the original uses the system InkToolbar palette.
pub const PEN_COLORS: [u32; 10] = [
    0x000000, 0xFFFFFF, 0xE81224, 0xF7630C, 0xFFF100, 0x16C60C, 0x00B7C3, 0x0078D4, 0x886CE4,
    0xE3008C,
];
pub const HIGHLIGHTER_COLORS: [u32; 6] =
    [0xFFFF00, 0x00FF00, 0x00FFFF, 0xFF00FF, 0xFF8C00, 0x6EB4FF];
/// Size ranges in DIP.
pub const PEN_SIZES: (f32, f32) = (1.0, 24.0);
pub const HIGHLIGHTER_SIZES: (f32, f32) = (4.0, 40.0);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub quick_markup: bool,
    pub color_format: Format,
    pub auto_copy_text: bool,
    pub remove_line_breaks: bool,
    pub pen_color: usize,
    pub pen_width: f32,
    pub highlighter_color: usize,
    pub highlighter_width: f32,
    /// The quick markup teaching tip was dismissed (or quick markup used).
    pub markup_tip_done: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            quick_markup: false,
            color_format: Format::Hex,
            auto_copy_text: false,
            remove_line_breaks: false,
            pen_color: 0,
            pen_width: 2.0,
            highlighter_color: 0,
            highlighter_width: 12.0,
            markup_tip_done: false,
        }
    }
}

impl Prefs {
    pub fn pen_rgb(&self) -> u32 {
        PEN_COLORS[self.pen_color.min(PEN_COLORS.len() - 1)]
    }
    pub fn highlighter_rgb(&self) -> u32 {
        HIGHLIGHTER_COLORS[self.highlighter_color.min(HIGHLIGHTER_COLORS.len() - 1)]
    }
}

fn path() -> std::path::PathBuf {
    // A test resident (SNIP_RS_INSTANCE) keeps its own file.
    let name = match std::env::var("SNIP_RS_INSTANCE") {
        Ok(i) if !i.is_empty() => format!("overlay.{i}.json"),
        _ => "overlay.json".into(),
    };
    crate::app::local_app_data().join("snip-rs").join(name)
}

pub fn load() -> Prefs {
    std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save(p: &Prefs) {
    let path = path();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(s) = serde_json::to_vec_pretty(p) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_take_defaults() {
        let p: Prefs = serde_json::from_str(r#"{"quick_markup": true}"#).unwrap();
        assert!(p.quick_markup);
        assert_eq!(p.pen_width, 2.0);
        assert_eq!(p.color_format, Format::Hex);
    }

    #[test]
    fn colour_index_out_of_range_is_clamped() {
        let p = Prefs {
            pen_color: 99,
            ..Default::default()
        };
        assert_eq!(p.pen_rgb(), 0xE3008C);
    }
}
