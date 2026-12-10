//! Colour picker text formats, as the original lists them:
//! HEX `#RRGGBB`, RGB `rgb(RRR, GGG, BBB)`, HSL `hsl(HHH, SSS%, LLL%)`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Format {
    #[default]
    Hex,
    Rgb,
    Hsl,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Hex, Format::Rgb, Format::Hsl];

    pub fn name(self) -> &'static str {
        match self {
            Format::Hex => "HEX",
            Format::Rgb => "RGB",
            Format::Hsl => "HSL",
        }
    }

    pub fn preview(self) -> &'static str {
        match self {
            Format::Hex => "#RRGGBB",
            Format::Rgb => "rgb(RRR, GGG, BBB)",
            Format::Hsl => "hsl(HHH, SSS%, LLL%)",
        }
    }

    pub fn format(self, r: u8, g: u8, b: u8) -> String {
        match self {
            Format::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
            Format::Rgb => format!("rgb({r}, {g}, {b})"),
            Format::Hsl => {
                let (h, s, l) = to_hsl(r, g, b);
                format!("hsl({h}, {s}%, {l}%)")
            }
        }
    }
}

/// Hue in degrees, saturation and lightness in percent, each rounded.
pub fn to_hsl(r: u8, g: u8, b: u8) -> (u32, u32, u32) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    let (h, s) = if d == 0.0 {
        (0.0, 0.0)
    } else {
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        (h, s)
    };
    (
        (h.round() as u32) % 360,
        (s * 100.0).round() as u32,
        (l * 100.0).round() as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(Format::Hex.format(0, 120, 212), "#0078D4");
        assert_eq!(Format::Rgb.format(0, 120, 212), "rgb(0, 120, 212)");
        assert_eq!(Format::Hsl.format(255, 0, 0), "hsl(0, 100%, 50%)");
        assert_eq!(Format::Hsl.format(255, 255, 255), "hsl(0, 0%, 100%)");
        assert_eq!(Format::Hsl.format(0, 0, 0), "hsl(0, 0%, 0%)");
        assert_eq!(Format::Hsl.format(0, 128, 0), "hsl(120, 100%, 25%)");
        assert_eq!(Format::Hsl.format(0, 120, 212), "hsl(206, 100%, 42%)");
        assert_eq!(Format::Hsl.format(255, 0, 128), "hsl(330, 100%, 50%)");
    }
}
