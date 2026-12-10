//! Design values in DIPs and sRGB, in one place so the parity harness can
//! drive them. Values marked TUNE are first guesses until a visual
//! measurement of the reference build lands; the rest come from the
//! original's XAML. Bar, button and menu metrics live in overlay/layout.rs
//! and colours in overlay/style.rs.

pub struct Overlay;

impl Overlay {
    /// Black overlay over the frozen frame outside the selection
    /// (SmokeOverlayBrush #99000000 in the original's theme dictionaries).
    pub const DIM_ALPHA: f32 = 0.6;
    /// White outline of the capture flash (StrokeThickness 4).
    pub const FLASH_OUTLINE: f64 = 4.0;
    /// SelectionBorderColor.
    pub const SELECTION_BORDER: u32 = 0xFFFFFF;
    /// Distance from an edge that still grabs it. TUNE
    pub const GRIP_TOLERANCE: f64 = 6.0;
}
