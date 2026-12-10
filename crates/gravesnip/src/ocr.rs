//! Text recognition with the OCR engine that ships with Windows
//! (Windows.Media.Ocr). Runs on the calling thread; call it off the UI
//! thread for large images. No network.

use crate::capture::Frame;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Bounding box in image pixels: x, y, width, height.
    pub rect: (f32, f32, f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub lines: Vec<Line>,
    /// Clockwise angle of the text in degrees, if the engine detected one.
    pub angle: Option<f64>,
}

impl Text {
    /// All lines joined with CRLF, the way Windows apps put text on the
    /// clipboard.
    pub fn joined(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    /// All text with line breaks replaced by spaces.
    #[allow(dead_code)] // API for the editor's text actions
    pub fn without_line_breaks(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Largest side the engine accepts (OcrEngine.MaxImageDimension).
pub fn max_dimension() -> u32 {
    OcrEngine::MaxImageDimension().unwrap_or(10000)
}

fn to_bitmap(f: &Frame) -> windows::core::Result<SoftwareBitmap> {
    let w = DataWriter::new()?;
    if f.stride == f.width * 4 {
        w.WriteBytes(&f.bgra)?;
    } else {
        for y in 0..f.height as usize {
            let s = y * f.stride as usize;
            w.WriteBytes(&f.bgra[s..s + f.width as usize * 4])?;
        }
    }
    let buf = w.DetachBuffer()?;
    SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buf,
        BitmapPixelFormat::Bgra8,
        f.width as i32,
        f.height as i32,
        BitmapAlphaMode::Premultiplied,
    )
}

/// Recognises text in `f` using the user's profile languages (falls back
/// to English). Images larger than the engine allows are scaled down and
/// the boxes scaled back up.
pub fn recognize(f: &Frame) -> windows::core::Result<Text> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().or_else(|_| {
        let en = windows::Globalization::Language::CreateLanguage(&windows::core::HSTRING::from(
            "en-US",
        ))?;
        OcrEngine::TryCreateFromLanguage(&en)
    })?;
    let max = max_dimension();
    let (src, scale) = if f.width.max(f.height) > max {
        let s = max as f32 / f.width.max(f.height) as f32;
        (crate::imaging::scale(f, s), 1.0 / s)
    } else {
        (f.clone(), 1.0)
    };
    let bmp = to_bitmap(&src)?;
    let res = engine.RecognizeAsync(&bmp)?.join()?;
    let mut out = Text {
        lines: Vec::new(),
        angle: res.TextAngle().ok().and_then(|a| a.Value().ok()),
    };
    for line in res.Lines()? {
        let mut words = Vec::new();
        for w in line.Words()? {
            let r = w.BoundingRect()?;
            words.push(Word {
                text: w.Text()?.to_string_lossy(),
                rect: (r.X * scale, r.Y * scale, r.Width * scale, r.Height * scale),
            });
        }
        out.lines.push(Line {
            text: line.Text()?.to_string_lossy(),
            words,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joins_lines() {
        let t = Text {
            lines: vec![
                Line {
                    text: "a b".into(),
                    words: vec![],
                },
                Line {
                    text: "c".into(),
                    words: vec![],
                },
            ],
            angle: None,
        };
        assert_eq!(t.joined(), "a b\r\nc");
        assert_eq!(t.without_line_breaks(), "a b c");
    }
}
