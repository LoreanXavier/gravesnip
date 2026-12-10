//! User settings, stored as JSON in `%LOCALAPPDATA%\gravesnip\settings.json`.
//!
//! Every field has a default so old files keep loading after we add new
//! fields. Unknown fields are ignored for the same reason.

use crate::recording::RecordingSettings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File next to the exe that turns on portable mode.
pub const PORTABLE_MARKER: &str = "portable.txt";

/// Root for everything the app writes (settings.json, temp, share,
/// metrics, overlay prefs). In order: an explicit override (the
/// `GRAVESNIP_DATA_DIR` environment variable, for tests), `data\` next to
/// the exe when a `portable.txt` is there, `%LOCALAPPDATA%\gravesnip`.
pub fn data_dir(
    env_override: Option<&Path>,
    exe_dir: Option<&Path>,
    local_app_data: &Path,
) -> PathBuf {
    if let Some(d) = env_override.filter(|d| !d.as_os_str().is_empty()) {
        return d.to_path_buf();
    }
    match exe_dir {
        Some(d) if d.join(PORTABLE_MARKER).is_file() => d.join("data"),
        _ => local_app_data.join("gravesnip"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// `#RRGGBB`, kept as a string so the JSON stays readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color(pub String);

impl Color {
    pub fn rgb(&self) -> Option<(u8, u8, u8)> {
        let h = self.0.strip_prefix('#')?;
        if h.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
}

/// A user defined global shortcut (fallback for people who want a key
/// combination other than Win+Shift+S / PrtScn).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    /// MOD_ALT=1, MOD_CONTROL=2, MOD_SHIFT=4, MOD_WIN=8
    pub modifiers: u32,
    pub vk: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Snipping
    pub auto_copy_changes: bool,
    pub auto_save_screenshots: bool,
    pub ask_to_save_edited: bool,
    pub multiple_windows: bool,
    pub snip_outline: bool,
    pub outline_color: Color,
    pub outline_thickness: u32,
    pub hdr_color_corrector: bool,
    pub screenshot_folder: Option<PathBuf>,
    // Screen recording
    pub auto_save_recordings: bool,
    pub mic_on_by_default: bool,
    pub system_audio_on_by_default: bool,
    pub recording_folder: Option<PathBuf>,
    pub recording: RecordingSettings,
    // App
    pub theme: Theme,
    pub start_at_login: bool,
    pub keep_resident: bool,
    pub check_for_updates: bool,
    /// Unix seconds of the last update check; 0 = never.
    pub last_update_check: u64,
    /// Newest version we already showed a notification for.
    pub update_notified: Option<String>,
    pub custom_hotkey: Option<Hotkey>,
    /// Shown once on first run to help the user pick us as the handler.
    pub handler_prompt_done: bool,
    /// Win+Shift+S opened gravesnip at the last settled look (see
    /// `handler::Watch`): a later change to another app is a loss.
    pub handler_was_default: bool,
    /// "Don't ask again" on the lost-default notification.
    pub handler_never_ask: bool,
    /// Last capture mode used, restored when the overlay opens.
    pub last_mode: Option<String>,
    pub last_delay_seconds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_copy_changes: true,
            auto_save_screenshots: true,
            ask_to_save_edited: true,
            multiple_windows: false,
            snip_outline: false,
            outline_color: Color("#E81123".into()),
            outline_thickness: 4,
            hdr_color_corrector: false,
            screenshot_folder: None,
            auto_save_recordings: true,
            mic_on_by_default: false,
            system_audio_on_by_default: true,
            recording_folder: None,
            recording: RecordingSettings::default(),
            theme: Theme::System,
            start_at_login: true,
            keep_resident: true,
            check_for_updates: true,
            last_update_check: 0,
            update_notified: None,
            custom_hotkey: None,
            handler_prompt_done: false,
            handler_was_default: false,
            handler_never_ask: false,
            last_mode: None,
            last_delay_seconds: 0,
        }
    }
}

impl Settings {
    pub fn default_path(local_app_data: &Path) -> PathBuf {
        local_app_data.join("gravesnip").join("settings.json")
    }

    /// Loads settings. A missing or broken file gives defaults; a broken
    /// file is kept next to it as `settings.json.bad` so nothing is lost.
    pub fn load(path: &Path) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(s) => match serde_json::from_str(&s) {
                Ok(v) => v,
                Err(_) => {
                    let _ = std::fs::rename(path, path.with_extension("json.bad"));
                    Settings::default()
                }
            },
            Err(_) => Settings::default(),
        }
    }

    /// Writes atomically: temp file then rename, so a crash mid-write never
    /// leaves a half written file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)
    }

    pub fn outline_thickness_clamped(&self) -> u32 {
        self.outline_thickness.clamp(1, 16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("gravesnip-core-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip_and_partial_files() {
        let d = tmpdir("rt");
        let p = Settings::default_path(&d);
        assert_eq!(Settings::load(&p), Settings::default());
        let s = Settings {
            multiple_windows: true,
            theme: Theme::Dark,
            ..Default::default()
        };
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        std::fs::write(&p, r#"{"snip_outline":true,"future_field":42}"#).unwrap();
        let l = Settings::load(&p);
        assert!(l.snip_outline);
        assert!(l.auto_copy_changes);
    }

    #[test]
    fn broken_file_is_kept_aside() {
        let d = tmpdir("bad");
        let p = d.join("settings.json");
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(Settings::load(&p), Settings::default());
        assert!(d.join("settings.json.bad").exists());
    }

    #[test]
    fn data_dir_precedence() {
        let d = tmpdir("datadir");
        let (exe, local, over) = (d.join("app"), d.join("local"), d.join("override"));
        std::fs::create_dir_all(&exe).unwrap();
        assert_eq!(data_dir(None, Some(&exe), &local), local.join("gravesnip"));
        assert_eq!(data_dir(None, None, &local), local.join("gravesnip"));
        assert_eq!(
            Settings::default_path(&local),
            data_dir(None, None, &local).join("settings.json")
        );
        std::fs::write(exe.join(PORTABLE_MARKER), "").unwrap();
        assert_eq!(data_dir(None, Some(&exe), &local), exe.join("data"));
        // The override wins over the portable marker; an empty one is ignored.
        assert_eq!(data_dir(Some(&over), Some(&exe), &local), over);
        assert_eq!(
            data_dir(Some(Path::new("")), Some(&exe), &local),
            exe.join("data")
        );
    }

    #[test]
    fn color_parse() {
        assert_eq!(Color("#E81123".into()).rgb(), Some((0xE8, 0x11, 0x23)));
        assert_eq!(Color("E81123".into()).rgb(), None);
        assert_eq!(Color("#E8112".into()).rgb(), None);
    }
}
