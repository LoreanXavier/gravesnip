//! Toolbar layout in DIPs, turned into physical pixels per monitor DPI.
//! Pure functions, so sizes and hit testing are unit tested.
//!
//! Sizes come from the original's XAML (re/notes/xaml.md 3.2, 4.2): bars
//! have a 1 px border, 4 px padding and a minimum height of 50; icon
//! buttons are 32x32 (40x40 on the quick markup bar); separators are 1x24
//! with 4 px margins; the snip/record switch is 80 wide.

use gravesnip_core::geometry::{to_px, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    // Main capture bar
    KindSwitch,
    ModeDrop,
    QuickMarkup,
    ColorPicker,
    TextExtractor,
    Close,
    // Colour picker and text extractor bars
    Back,
    Format,
    CopyAll,
    Options,
    Cancel,
    // Quick markup floating bar
    Capture,
    CaptureMenu,
    Share,
    /// Quick markup text tool ("Add text").
    Text,
    // Text edit bar.
    FontFamily,
    FontSize,
    Bold,
    Italic,
    Underline,
    Align,
    TextColor,
    TextBg,
    Pen,
    Highlighter,
    Eraser,
    Shapes,
    Undo,
    Redo,
    Delete,
    // Recording bar before recording starts
    RecStart,
    RecTimer,
    RecMic,
    RecSystem,
    RecCancel,
    // Not clickable
    Separator,
}

impl Id {
    pub fn is_separator(self) -> bool {
        self == Id::Separator
    }
}

/// One child of a horizontal bar, in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub id: Id,
    pub w: f64,
    pub h: f64,
    /// Left and right margins.
    pub ml: f64,
    pub mr: f64,
}

const fn item(id: Id, w: f64, h: f64, ml: f64, mr: f64) -> Item {
    Item { id, w, h, ml, mr }
}

const fn sep(ml: f64, mr: f64) -> Item {
    item(Id::Separator, 1.0, 24.0, ml, mr)
}

/// Chrome of a bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarStyle {
    pub border: f64,
    pub pad_x: f64,
    pub pad_y: f64,
    pub min_h: f64,
    pub min_w: f64,
    /// StackPanel spacing between children.
    pub spacing: f64,
    pub radius: f64,
}

pub const CAPTURE_BAR: BarStyle = BarStyle {
    border: 1.0,
    pad_x: 4.0,
    pad_y: 4.0,
    min_h: 50.0,
    min_w: 0.0,
    spacing: 0.0,
    radius: 8.0,
};
pub const PICKER_BAR: BarStyle = BarStyle {
    spacing: 4.0,
    ..CAPTURE_BAR
};
pub const TEXT_BAR: BarStyle = BarStyle {
    spacing: 4.0,
    radius: 7.0,
    ..CAPTURE_BAR
};
/// The quick markup bar is a fixed 50 high stack of 40x40 buttons.
pub const MARKUP_BAR: BarStyle = BarStyle {
    border: 1.0,
    pad_x: 0.0,
    pad_y: 0.0,
    min_h: 50.0,
    min_w: 300.0,
    spacing: 0.0,
    radius: 8.0,
};

/// What the main bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MainBar {
    pub kind_switch: bool,
    /// Snip modes: mode dropdown and quick markup.
    pub snip: bool,
    /// Colour picker and text extractor (snip modes only).
    pub aux: bool,
}

pub fn main_bar(b: MainBar) -> Vec<Item> {
    let mut v = Vec::new();
    if b.kind_switch {
        v.push(item(Id::KindSwitch, 80.0, 32.0, 4.0, 4.0));
    }
    if b.snip {
        v.push(item(Id::ModeDrop, 56.0, 32.0, 0.0, 0.0));
        v.push(item(Id::QuickMarkup, 32.0, 32.0, 4.0, 4.0));
        if b.aux {
            // Auxiliary mode toolbar, separator visible, two pinned modes.
            v.push(sep(4.0, 4.0));
            v.push(item(Id::ColorPicker, 32.0, 32.0, 4.0, 4.0));
            v.push(item(Id::TextExtractor, 32.0, 32.0, 4.0, 4.0));
        }
    }
    v.push(sep(4.0, 4.0));
    v.push(item(Id::Close, 32.0, 32.0, 4.0, 4.0));
    v
}

/// Colour picker bar. `format_w` is the measured width of the format
/// dropdown (its text plus padding and chevron).
pub fn picker_bar(format_w: f64) -> Vec<Item> {
    vec![
        item(Id::Back, 32.0, 32.0, 4.0, 0.0),
        sep(4.0, 0.0),
        item(Id::Format, format_w, 32.0, 0.0, 0.0),
        sep(0.0, 4.0),
        item(Id::Cancel, 32.0, 32.0, 0.0, 4.0),
    ]
}

/// Text extractor bar. `copy_w` is the measured "Copy all text" button.
/// The original's RecordingOverlayToolbar before recording: ContentGrid
/// MinHeight 50, Padding 5,0,4,0, radius 7.
pub const RECORD_BAR: BarStyle = BarStyle {
    border: 1.0,
    pad_x: 4.0,
    pad_y: 0.0,
    min_h: 50.0,
    min_w: 0.0,
    spacing: 0.0,
    radius: 7.0,
};

/// Start (accent, MinWidth 94, margin 0,0,4,0), the duration timer
/// (margin 8,0,8,0), microphone and system audio toggles, a 1x24
/// separator (margin 4,0,4,0) and Cancel. `start_w` and `timer_w` are the
/// measured widths. With more than one mic (`multi_mic`) the mic toggle
/// is the 56 wide dropdown button (MultiMicrophoneToggleButton).
pub fn record_bar(start_w: f64, timer_w: f64, multi_mic: bool) -> Vec<Item> {
    vec![
        item(Id::RecStart, start_w.max(94.0), 32.0, 1.0, 4.0),
        item(Id::RecTimer, timer_w, 20.0, 8.0, 8.0),
        item(
            Id::RecMic,
            if multi_mic { 56.0 } else { 32.0 },
            32.0,
            0.0,
            0.0,
        ),
        item(Id::RecSystem, 32.0, 32.0, 0.0, 0.0),
        sep(4.0, 4.0),
        item(Id::RecCancel, 32.0, 32.0, 0.0, 0.0),
    ]
}

pub fn text_bar(copy_w: f64) -> Vec<Item> {
    vec![
        item(Id::Back, 32.0, 32.0, 4.0, 0.0),
        sep(4.0, 0.0),
        item(Id::CopyAll, copy_w, 32.0, 4.0, 4.0),
        item(Id::Options, 32.0, 32.0, 0.0, 0.0),
        sep(4.0, 4.0),
        item(Id::Cancel, 32.0, 32.0, 0.0, 4.0),
    ]
}

/// Width of the split button's chevron part.
/// Text edit bar under the quick markup bar while the text tool is on
/// (the original's TextEditToolbar: 48 high, font 170 wide, size 68).
pub const TEXT_EDIT_BAR: BarStyle = BarStyle {
    border: 1.0,
    pad_x: 4.0,
    pad_y: 0.0,
    min_h: 48.0,
    min_w: 0.0,
    spacing: 0.0,
    radius: 8.0,
};

pub fn text_edit_bar() -> Vec<Item> {
    let b = |id| item(id, 32.0, 32.0, 2.0, 2.0);
    vec![
        item(Id::FontFamily, 170.0, 32.0, 4.0, 4.0),
        item(Id::FontSize, 68.0, 32.0, 8.0, 8.0),
        sep(0.0, 4.0),
        b(Id::Bold),
        b(Id::Italic),
        b(Id::Underline),
        sep(4.0, 4.0),
        item(Id::Align, 52.0, 32.0, 2.0, 2.0),
        item(Id::TextColor, 52.0, 32.0, 2.0, 2.0),
        item(Id::TextBg, 52.0, 32.0, 2.0, 4.0),
    ]
}

pub const SPLIT_CHEVRON_W: f64 = 32.0;

/// Quick markup floating bar. `capture_w` is the measured main part of the
/// Capture split button (text plus 12 px padding on both sides).
pub fn markup_bar(capture_w: f64) -> Vec<Item> {
    let b = |id| item(id, 40.0, 40.0, 0.0, 0.0);
    vec![
        item(Id::Capture, capture_w, 32.0, 8.0, 0.0),
        item(Id::CaptureMenu, SPLIT_CHEVRON_W, 32.0, 0.0, 4.0),
        b(Id::Share),
        sep(4.0, 4.0),
        b(Id::Pen),
        b(Id::Highlighter),
        b(Id::Eraser),
        b(Id::Shapes),
        b(Id::Text),
        sep(4.0, 4.0),
        b(Id::Undo),
        b(Id::Redo),
        sep(4.0, 4.0),
        item(Id::Delete, 40.0, 40.0, 0.0, 4.0),
    ]
}

/// A laid out bar: outer rectangle and item rectangles, relative to the
/// bar's top-left corner, in physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub w: i32,
    pub h: i32,
    pub items: Vec<(Id, Rect)>,
}

impl Laid {
    pub fn offset(&self, x: i32, y: i32) -> Vec<(Id, Rect)> {
        self.items
            .iter()
            .map(|(i, r)| (*i, r.offset(x, y)))
            .collect()
    }
}

/// Lays out `items` left to right inside `style`, centred vertically.
/// Positions are accumulated in DIPs and rounded once per edge, like XAML
/// layout rounding, so a bar is the same at any position.
pub fn lay_out(style: &BarStyle, items: &[Item], dpi: u32) -> Laid {
    let mut x = style.border + style.pad_x;
    let mut content_h: f64 = 0.0;
    for it in items {
        content_h = content_h.max(it.h);
    }
    let inner_h = (style.min_h - 2.0 * (style.border + style.pad_y)).max(content_h);
    let h = inner_h + 2.0 * (style.border + style.pad_y);
    let mut out = Vec::new();
    for (n, it) in items.iter().enumerate() {
        if n > 0 {
            x += style.spacing;
        }
        x += it.ml;
        let y = style.border + style.pad_y + (inner_h - it.h) / 2.0;
        let r = Rect::new(
            to_px(x, dpi),
            to_px(y, dpi),
            to_px(x + it.w, dpi),
            to_px(y + it.h, dpi),
        );
        out.push((it.id, r));
        x += it.w + it.mr;
    }
    let w = (x + style.pad_x + style.border).max(style.min_w);
    Laid {
        w: to_px(w, dpi),
        h: to_px(h, dpi),
        items: out,
    }
}

/// Main bar position on a monitor of width `mon_w` px: centred, 12 DIP
/// from the top (ToolbarMargin 8,12,8,8).
pub fn main_bar_origin(mon_w: i32, bar_w: i32, dpi: u32) -> (i32, i32) {
    ((mon_w - bar_w) / 2, to_px(12.0, dpi))
}

/// Where the floating quick markup bar goes: centred under the selection
/// with an 8 DIP gap; above it if there is no room below; inside the
/// selection's bottom edge if there is no room either way. Kept on the
/// monitor (`mon` in the same coordinates as `sel`).
pub fn floating_origin(sel: &Rect, mon: &Rect, bar_w: i32, bar_h: i32, dpi: u32) -> (i32, i32) {
    let gap = to_px(8.0, dpi);
    let x = (sel.left + sel.right) / 2 - bar_w / 2;
    let x = x.clamp(
        mon.left + gap,
        (mon.right - gap - bar_w).max(mon.left + gap),
    );
    let y = if sel.bottom + gap + bar_h <= mon.bottom - gap {
        sel.bottom + gap
    } else if sel.top - gap - bar_h >= mon.top + gap {
        sel.top - gap - bar_h
    } else {
        (sel.bottom - gap - bar_h).max(mon.top + gap)
    };
    (x, y)
}

pub fn hit(items: &[(Id, Rect)], x: i32, y: i32) -> Option<Id> {
    items
        .iter()
        .find(|(id, r)| {
            !id.is_separator() && r.contains(gravesnip_core::geometry::Point::new(x, y))
        })
        .map(|(id, _)| *id)
}

/// Keyboard focus order: every clickable item, left to right.
pub fn focusable(items: &[(Id, Rect)]) -> Vec<Id> {
    items
        .iter()
        .filter(|(id, _)| !id.is_separator() && *id != Id::RecTimer)
        .map(|(id, _)| *id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_bar_at_100_percent() {
        let l = lay_out(
            &CAPTURE_BAR,
            &main_bar(MainBar {
                kind_switch: true,
                snip: true,
                aux: true,
            }),
            96,
        );
        assert_eq!(l.h, 50);
        // 1+4 | 4+80+4 | 56 | 4+32+4 | 4+1+4 | 4+32+4 | 4+32+4 | 4+1+4 | 4+32+4 | 4+1
        assert_eq!(l.w, 5 + 88 + 56 + 40 + 9 + 40 + 40 + 9 + 40 + 5);
        let ids: Vec<Id> = l.items.iter().map(|x| x.0).collect();
        assert_eq!(
            ids,
            vec![
                Id::KindSwitch,
                Id::ModeDrop,
                Id::QuickMarkup,
                Id::Separator,
                Id::ColorPicker,
                Id::TextExtractor,
                Id::Separator,
                Id::Close
            ]
        );
        // Buttons are vertically centred: 9 px above a 32 px button.
        let close = l.items.last().unwrap().1;
        assert_eq!((close.top, close.height(), close.width()), (9, 32, 32));
        assert_eq!(l.items[3].1.height(), 24);
        assert_eq!(l.items[0].1.left, 9);
    }

    #[test]
    fn main_bar_scales_with_dpi() {
        let items = main_bar(MainBar {
            kind_switch: true,
            snip: true,
            aux: true,
        });
        let a = lay_out(&CAPTURE_BAR, &items, 96);
        let b = lay_out(&CAPTURE_BAR, &items, 144);
        assert_eq!(b.h, 75);
        assert!((b.w - a.w * 3 / 2).abs() <= 1);
        let c = lay_out(&CAPTURE_BAR, &items, 120);
        assert!((c.w as f64 - a.w as f64 * 1.25).abs() <= 1.0);
    }

    #[test]
    fn record_bar_has_switch_and_close_only() {
        let l = lay_out(
            &CAPTURE_BAR,
            &main_bar(MainBar {
                kind_switch: true,
                snip: false,
                aux: true,
            }),
            96,
        );
        let ids: Vec<Id> = l.items.iter().map(|x| x.0).collect();
        assert_eq!(ids, vec![Id::KindSwitch, Id::Separator, Id::Close]);
    }

    #[test]
    fn hit_and_focus_skip_separators() {
        let l = lay_out(
            &CAPTURE_BAR,
            &main_bar(MainBar {
                kind_switch: false,
                snip: true,
                aux: true,
            }),
            96,
        );
        let sep = l.items.iter().find(|x| x.0 == Id::Separator).unwrap().1;
        assert_eq!(hit(&l.items, sep.left, sep.top + 2), None);
        let close = l.items.last().unwrap().1;
        assert_eq!(
            hit(&l.items, close.left + 1, close.top + 1),
            Some(Id::Close)
        );
        assert_eq!(focusable(&l.items).len(), 5);
    }

    #[test]
    fn record_bar_mic_dropdown_is_56_wide() {
        let one = lay_out(&RECORD_BAR, &record_bar(94.0, 60.0, false), 96);
        let many = lay_out(&RECORD_BAR, &record_bar(94.0, 60.0, true), 96);
        let mic = |l: &Laid| l.items.iter().find(|x| x.0 == Id::RecMic).unwrap().1;
        assert_eq!(mic(&one).width(), 32);
        assert_eq!(mic(&many).width(), 56);
        assert_eq!(mic(&many).height(), 32);
        assert_eq!(many.w - one.w, 24);
    }

    #[test]
    fn markup_bar_min_width_and_height() {
        let l = lay_out(&MARKUP_BAR, &markup_bar(80.0), 96);
        assert_eq!(l.h, 50);
        assert!(l.w >= 300);
        let pen = l.items.iter().find(|x| x.0 == Id::Pen).unwrap().1;
        assert_eq!((pen.width(), pen.height(), pen.top), (40, 40, 5));
    }

    #[test]
    fn floating_bar_placement() {
        let mon = Rect::xywh(0, 0, 2560, 1440);
        let (x, y) = floating_origin(&Rect::new(100, 100, 500, 400), &mon, 400, 50, 96);
        assert_eq!((x, y), (100, 408));
        // No room below: above the selection.
        let (_, y) = floating_origin(&Rect::new(100, 1000, 500, 1420), &mon, 400, 50, 96);
        assert_eq!(y, 1000 - 8 - 50);
        // Whole monitor selected: inside the bottom edge.
        let (_, y) = floating_origin(&mon, &mon, 400, 50, 96);
        assert_eq!(y, 1440 - 8 - 50);
        // Kept on the monitor horizontally.
        let (x, _) = floating_origin(&Rect::new(0, 100, 40, 200), &mon, 400, 50, 96);
        assert_eq!(x, 8);
    }
}
