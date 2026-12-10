//! Screen recording options. This group does not exist in the original;
//! it is the one place the plan allows us to add settings.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    #[default]
    Native,
    P1440,
    P1080,
    P720,
}

impl Resolution {
    fn max_height(self) -> Option<u32> {
        match self {
            Resolution::Native => None,
            Resolution::P1440 => Some(1440),
            Resolution::P1080 => Some(1080),
            Resolution::P720 => Some(720),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Standard,
    #[default]
    High,
    Maximum,
    /// Fixed bitrate in kbps, see `RecordingSettings::bitrate_kbps`.
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingSettings {
    pub resolution: Resolution,
    /// 30, 60, or the display refresh rate (stored as the number).
    pub fps: u32,
    pub codec: Codec,
    pub quality: Quality,
    pub bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    pub show_cursor: bool,
    /// Capture endpoint id picked on the recording bar (the original's
    /// `SelectedMicrophoneId`). None is the system default device.
    pub mic_device: Option<String>,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        RecordingSettings {
            resolution: Resolution::Native,
            fps: 60,
            codec: Codec::H264,
            quality: Quality::High,
            bitrate_kbps: 0,
            audio_bitrate_kbps: 192,
            show_cursor: true,
            mic_device: None,
        }
    }
}

/// Final encoder parameters for one recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncoderConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: Codec,
    pub bitrate_bps: u32,
    pub audio_bitrate_bps: u32,
}

/// Encoders need even dimensions for 4:2:0 chroma.
fn even(v: u32) -> u32 {
    (v & !1).max(2)
}

impl RecordingSettings {
    /// Picks the output size, frame rate and bitrate for a capture region.
    /// `refresh` is the refresh rate of the monitor being recorded.
    pub fn resolve(
        &self,
        src_w: u32,
        src_h: u32,
        refresh: u32,
        codec_ok: impl Fn(Codec) -> bool,
    ) -> EncoderConfig {
        let (mut w, mut h) = (src_w.max(2), src_h.max(2));
        if let Some(max_h) = self.resolution.max_height() {
            if h > max_h {
                w = ((w as u64 * max_h as u64 + h as u64 / 2) / h as u64) as u32;
                h = max_h;
            }
        }
        let (w, h) = (even(w), even(h));
        let fps = self.fps.clamp(1, refresh.max(30));
        let codec = if codec_ok(self.codec) {
            self.codec
        } else {
            Codec::H264
        };
        // Bits per pixel per frame. H.264 needs more than HEVC/AV1 for the
        // same look; screen content is sharp text, so the numbers are higher
        // than for camera video.
        let bpp = match (self.quality, codec) {
            (Quality::Standard, Codec::H264) => 0.08,
            (Quality::High, Codec::H264) => 0.15,
            (Quality::Maximum, Codec::H264) => 0.30,
            (Quality::Standard, _) => 0.05,
            (Quality::High, _) => 0.10,
            (Quality::Maximum, _) => 0.20,
            (Quality::Custom, _) => 0.0,
        };
        let bitrate_bps = if self.quality == Quality::Custom && self.bitrate_kbps > 0 {
            self.bitrate_kbps.saturating_mul(1000)
        } else {
            let b = w as f64 * h as f64 * fps as f64 * bpp;
            b.clamp(1_000_000.0, 200_000_000.0) as u32
        };
        EncoderConfig {
            width: w,
            height: h,
            fps,
            codec,
            bitrate_bps,
            audio_bitrate_bps: self.audio_bitrate_kbps.clamp(64, 320) * 1000,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_keeps_size_and_rounds_even() {
        let c = RecordingSettings::default().resolve(2561, 1441, 144, |_| true);
        assert_eq!((c.width, c.height, c.fps), (2560, 1440, 60));
        assert_eq!(c.codec, Codec::H264);
        assert!(c.bitrate_bps > 20_000_000);
    }

    #[test]
    fn downscale_keeps_aspect() {
        let s = RecordingSettings {
            resolution: Resolution::P1080,
            ..Default::default()
        };
        let c = s.resolve(3840, 2160, 60, |_| true);
        assert_eq!((c.width, c.height), (1920, 1080));
        // Never upscales.
        let c = s.resolve(800, 600, 60, |_| true);
        assert_eq!((c.width, c.height), (800, 600));
    }

    #[test]
    fn fps_limited_by_refresh_and_codec_fallback() {
        let s = RecordingSettings {
            fps: 144,
            codec: Codec::Av1,
            ..Default::default()
        };
        let c = s.resolve(1920, 1080, 60, |k| k != Codec::Av1);
        assert_eq!(c.fps, 60);
        assert_eq!(c.codec, Codec::H264);
    }

    #[test]
    fn custom_bitrate() {
        let s = RecordingSettings {
            quality: Quality::Custom,
            bitrate_kbps: 12_000,
            audio_bitrate_kbps: 999,
            ..Default::default()
        };
        let c = s.resolve(1920, 1080, 60, |_| true);
        assert_eq!(c.bitrate_bps, 12_000_000);
        assert_eq!(c.audio_bitrate_bps, 320_000);
    }

    #[test]
    fn settings_json_defaults_fill_missing_fields() {
        let s: RecordingSettings = serde_json::from_str(r#"{"fps":30}"#).unwrap();
        assert_eq!(s.fps, 30);
        assert_eq!(s.resolution, Resolution::Native);
        assert_eq!(s.mic_device, None);
    }

    #[test]
    fn mic_device_round_trips() {
        let s = RecordingSettings {
            mic_device: Some("{0.0.1.00000000}.{abc}".into()),
            ..Default::default()
        };
        let j = serde_json::to_string(&s).unwrap();
        let back: RecordingSettings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.mic_device.as_deref(), Some("{0.0.1.00000000}.{abc}"));
    }
}
