//! Text extractor results on the overlay: recognised words in reading
//! order with their boxes in virtual-desktop pixels, and a selection range
//! the user drags across. Pure and unit tested; OCR itself is crate::ocr.

use gravesnip_core::geometry::{Point, Rect};

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub line: usize,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub words: Vec<Word>,
    /// Inclusive range of selected word indices.
    pub sel: Option<(usize, usize)>,
}

impl Words {
    /// From OCR output: boxes are relative to the scanned area at `origin`.
    pub fn from_ocr(t: &crate::ocr::Text, origin: Point) -> Words {
        let mut words = Vec::new();
        for (li, l) in t.lines.iter().enumerate() {
            for w in &l.words {
                let (x, y, ww, hh) = w.rect;
                let r = Rect::new(
                    origin.x + x.floor() as i32,
                    origin.y + y.floor() as i32,
                    origin.x + (x + ww).ceil() as i32,
                    origin.y + (y + hh).ceil() as i32,
                );
                words.push(Word {
                    text: w.text.clone(),
                    line: li,
                    rect: r,
                });
            }
        }
        Words { words, sel: None }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Index of the word under `p`, or the nearest one within `slop` px.
    pub fn word_at(&self, p: Point, slop: i32) -> Option<usize> {
        let d = |r: &Rect| {
            let dx = (r.left - p.x).max(p.x - (r.right - 1)).max(0);
            let dy = (r.top - p.y).max(p.y - (r.bottom - 1)).max(0);
            dx.max(dy)
        };
        self.words
            .iter()
            .enumerate()
            .map(|(i, w)| (i, d(&w.rect)))
            .filter(|(_, dd)| *dd <= slop)
            .min_by_key(|(_, dd)| *dd)
            .map(|(i, _)| i)
    }

    pub fn select(&mut self, a: usize, b: usize) {
        self.sel = Some((a.min(b), a.max(b)));
    }

    pub fn select_all(&mut self) {
        if !self.words.is_empty() {
            self.sel = Some((0, self.words.len() - 1));
        }
    }

    pub fn is_selected(&self, i: usize) -> bool {
        self.sel.is_some_and(|(a, b)| i >= a && i <= b)
    }

    fn join(&self, range: std::ops::RangeInclusive<usize>, remove_breaks: bool) -> String {
        let mut out = String::new();
        let mut last_line = None;
        for i in range {
            let Some(w) = self.words.get(i) else { break };
            if let Some(l) = last_line {
                out.push_str(if l != w.line && !remove_breaks {
                    "\r\n"
                } else {
                    " "
                });
            }
            out.push_str(&w.text);
            last_line = Some(w.line);
        }
        out
    }

    pub fn all_text(&self, remove_breaks: bool) -> String {
        if self.words.is_empty() {
            return String::new();
        }
        self.join(0..=self.words.len() - 1, remove_breaks)
    }

    pub fn selected_text(&self, remove_breaks: bool) -> Option<String> {
        self.sel.map(|(a, b)| self.join(a..=b, remove_breaks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::{Line, Text, Word as OWord};

    fn sample() -> Words {
        let w = |t: &str, x: f32, y: f32| OWord {
            text: t.into(),
            rect: (x, y, 30.0, 10.0),
        };
        let t = Text {
            lines: vec![
                Line {
                    text: "Hello there".into(),
                    words: vec![w("Hello", 0.0, 0.0), w("there", 40.0, 0.0)],
                },
                Line {
                    text: "General".into(),
                    words: vec![w("General", 0.0, 20.0)],
                },
            ],
            angle: None,
        };
        Words::from_ocr(&t, Point::new(100, 200))
    }

    #[test]
    fn boxes_are_offset() {
        let s = sample();
        assert_eq!(s.words[1].rect, Rect::new(140, 200, 170, 210));
        assert_eq!(s.word_at(Point::new(145, 205), 0), Some(1));
        assert_eq!(s.word_at(Point::new(133, 205), 0), None);
        assert_eq!(s.word_at(Point::new(133, 205), 6), Some(0));
    }

    #[test]
    fn text_with_and_without_breaks() {
        let mut s = sample();
        assert_eq!(s.all_text(false), "Hello there\r\nGeneral");
        assert_eq!(s.all_text(true), "Hello there General");
        assert_eq!(s.selected_text(false), None);
        s.select(2, 1);
        assert_eq!(s.selected_text(false).unwrap(), "there\r\nGeneral");
        assert!(s.is_selected(1) && !s.is_selected(0));
        s.select_all();
        assert_eq!(s.sel, Some((0, 2)));
    }
}
