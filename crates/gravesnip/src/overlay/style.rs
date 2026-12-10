//! Colours of the overlay chrome per theme, as 0xAARRGGBB.
//!
//! App brushes come from the original's theme dictionaries (re/notes/xaml.md
//! 4.3). WinUI tokens the app only references (TextFillColorPrimary,
//! AccentFillColorDefault, ...) are the published WinUI 2.8 values, typed
//! from memory and marked TUNE until a reference capture confirms them.

use windows::core::w;
use windows::Win32::System::Registry::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// SystemAccentColor and its Light2 / Dark1 shades (0xRRGGBB).
    pub accent: u32,
    pub accent_light2: u32,
    pub accent_dark1: u32,
}

pub fn argb(a: f32, rgb: u32) -> u32 {
    ((a.clamp(0.0, 1.0) * 255.0).round() as u32) << 24 | (rgb & 0xFF_FFFF)
}

impl Palette {
    pub fn current() -> Palette {
        let accent = crate::theme::accent();
        let (l2, d1) = accent_shades().unwrap_or((lighten(accent, 0.45), darken(accent, 0.2)));
        Palette {
            dark: crate::theme::is_dark(),
            accent,
            accent_light2: l2,
            accent_dark1: d1,
        }
    }

    fn pick(&self, dark: u32, light: u32) -> u32 {
        if self.dark {
            dark
        } else {
            light
        }
    }

    /// AccentFillColorDefault: Light2 on dark, Dark1 on light.
    pub fn accent_fill(&self) -> u32 {
        0xFF00_0000
            | if self.dark {
                self.accent_light2
            } else {
                self.accent_dark1
            }
    }
    /// AccentFillColorSecondary (pointer over): same colour at 90 %.
    pub fn accent_fill_hover(&self) -> u32 {
        argb(0.9, self.accent_fill())
    }
    /// AccentFillColorTertiary (pressed): same colour at 80 %.
    pub fn accent_fill_pressed(&self) -> u32 {
        argb(0.8, self.accent_fill())
    }
    /// TextOnAccentFillColorPrimary.
    pub fn text_on_accent(&self) -> u32 {
        self.pick(0xFF00_0000, 0xFFFF_FFFF)
    }
    /// TextFillColorPrimary. TUNE
    pub fn text(&self) -> u32 {
        self.pick(0xFFFF_FFFF, 0xE400_0000)
    }
    /// TextFillColorSecondary. TUNE
    pub fn text_secondary(&self) -> u32 {
        self.pick(0xC5FF_FFFF, 0x9E00_0000)
    }
    /// SystemBaseHighColor, the base of the app's subtle brushes.
    fn base_high(&self) -> u32 {
        self.pick(0xFFFF_FFFF, 0xFF00_0000)
    }
    /// SubtleButtonHoverBackgroundBrush (app brush).
    pub fn subtle_hover(&self) -> u32 {
        self.pick(argb(0.0605, 0xFFFFFF), argb(0.0373, 0x000000))
    }
    /// SubtleButtonPressedBackgroundBrush (app brush).
    pub fn subtle_pressed(&self) -> u32 {
        self.pick(argb(0.0419, 0xFFFFFF), argb(0.0241, 0x000000))
    }
    /// SubtleButtonPressedForegroundBrush (app brush).
    pub fn subtle_pressed_text(&self) -> u32 {
        argb(if self.dark { 0.786 } else { 0.6063 }, self.base_high())
    }
    /// SubtleButtonHoverForegroundBrush (app brush).
    pub fn subtle_hover_text(&self) -> u32 {
        argb(if self.dark { 1.0 } else { 0.8956 }, self.base_high())
    }
    /// ControlFillColorSecondary: a default-style Button under the pointer.
    pub fn control_fill_secondary(&self) -> u32 {
        self.pick(0x15FF_FFFF, 0x80F9_F9F9)
    }
    /// ControlFillColorTertiary: a default-style Button pressed.
    pub fn control_fill_tertiary(&self) -> u32 {
        self.pick(0x08FF_FFFF, 0x4DF9_F9F9)
    }
    /// SeparatorColorBrush: BaseHigh at 8.37 % (dark) / 8.03 % (light).
    pub fn separator(&self) -> u32 {
        argb(if self.dark { 0.0837 } else { 0.0803 }, self.base_high())
    }
    /// RectangularSeparatorStroke (floating markup bar).
    pub fn separator_rect(&self) -> u32 {
        self.pick(0x14FF_FFFF, 0x1400_0000)
    }
    /// ControlBorderBrush = SystemBaseLowColor.
    pub fn bar_border(&self) -> u32 {
        self.pick(0x33FF_FFFF, 0x3300_0000)
    }
    /// SurfaceStrokeColorFlyout. TUNE
    pub fn flyout_border(&self) -> u32 {
        self.pick(0x3300_0000, 0x0F00_0000)
    }
    /// SurfaceStrokeColorDefault (tooltips, size popup). TUNE
    pub fn tooltip_border(&self) -> u32 {
        0x6675_7575
    }
    /// Tint of the acrylic under the bars (AcrylicBackgroundFillColorDefault
    /// backup colour in the app's dictionaries) and its strength. TUNE
    pub fn acrylic_tint(&self) -> (u32, f32) {
        if self.dark {
            (0x2C2C2C, 0.80)
        } else {
            (0xFCFCFC, 0.80)
        }
    }
    /// Solid flyout / menu background (CommandBarFlyout backup). TUNE
    pub fn flyout_bg(&self) -> u32 {
        self.pick(0xFF2C_2C2C, 0xFFF9_F9F9)
    }
    /// ToggleSwitch track, knob and borders of the snip/record switch
    /// (CaptureModeToggleSwitch dictionaries).
    pub fn switch_track(&self) -> u32 {
        self.pick(argb(0.1, 0x000000), argb(0.0241, 0x000000))
    }
    pub fn switch_outer(&self) -> u32 {
        self.pick(argb(0.0698, 0xFFFFFF), argb(0.0578, 0x000000))
    }
    pub fn switch_knob(&self) -> u32 {
        self.pick(argb(0.0605, 0xFFFFFF), argb(0.7, 0xFFFFFF))
    }
    pub fn switch_knob_border(&self) -> u32 {
        self.pick(argb(0.093, 0xFFFFFF), argb(0.1622, 0x000000))
    }
    /// Focus visual: outer and inner strokes. TUNE
    pub fn focus_outer(&self) -> u32 {
        self.pick(0xFFFF_FFFF, 0xE400_0000)
    }
    pub fn focus_inner(&self) -> u32 {
        self.pick(0xB300_0000, 0xB3FF_FFFF)
    }
    /// SelectionHandleBorderColor = ControlStrokeColorOnAccentSecondary. TUNE
    pub fn handle_border(&self) -> u32 {
        0x6600_0000
    }
    /// InfoBar informational background (app brush).
    pub fn infobar_bg(&self) -> u32 {
        self.pick(0xFF2C_2C2C, 0xFFFF_FFFF)
    }
    /// TextActionsMaskFillBrush: dims what is not text in text extractor.
    pub fn text_mask(&self) -> u32 {
        0xA050_5050
    }
}

fn lighten(c: u32, t: f32) -> u32 {
    let f = |v: u32| (v as f32 + (255.0 - v as f32) * t).round() as u32;
    (f(c >> 16 & 0xFF) << 16) | (f(c >> 8 & 0xFF) << 8) | f(c & 0xFF)
}

fn darken(c: u32, t: f32) -> u32 {
    let f = |v: u32| (v as f32 * (1.0 - t)).round() as u32;
    (f(c >> 16 & 0xFF) << 16) | (f(c >> 8 & 0xFF) << 8) | f(c & 0xFF)
}

/// Light2 and Dark1 from the shell's AccentPalette (8 RGBA entries:
/// Light3, Light2, Light1, Base, Dark1, Dark2, Dark3, unused).
fn accent_shades() -> Option<(u32, u32)> {
    let mut buf = [0u8; 32];
    let mut n = buf.len() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut n),
        )
    };
    if r.is_err() || n < 32 {
        return None;
    }
    let at =
        |i: usize| (buf[i * 4] as u32) << 16 | (buf[i * 4 + 1] as u32) << 8 | buf[i * 4 + 2] as u32;
    Some((at(1), at(4)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argb_packs() {
        assert_eq!(argb(1.0, 0x123456), 0xFF12_3456);
        assert_eq!(argb(0.6, 0x000000), 0x9900_0000);
    }

    #[test]
    fn accent_fill_by_theme() {
        let p = Palette {
            dark: true,
            accent: 0x0078D4,
            accent_light2: 0x99EBFF,
            accent_dark1: 0x005A9E,
        };
        assert_eq!(p.accent_fill(), 0xFF99_EBFF);
        assert_eq!(p.text_on_accent(), 0xFF00_0000);
        let l = Palette { dark: false, ..p };
        assert_eq!(l.accent_fill(), 0xFF00_5A9E);
        assert_eq!(l.text_on_accent(), 0xFFFF_FFFF);
    }
}
