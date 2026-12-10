//! Design values in DIPs and sRGB, in one place so the parity harness can
//! drive them. Values marked TUNE are first guesses until the XAML/visual
//! measurement of the reference build lands; the rest are measured.

pub struct Overlay;

impl Overlay {
    /// Black overlay over the frozen frame outside the selection
    /// (SmokeOverlayBrush #99000000 in the original's theme dictionaries).
    pub const DIM_ALPHA: f32 = 0.6;
    /// White outline of the capture flash (StrokeThickness 4).
    pub const FLASH_OUTLINE: f64 = 4.0;
    pub const SELECTION_BORDER: u32 = 0xFFFFFF; // TUNE
    pub const SELECTION_BORDER_WIDTH: f64 = 1.0; // TUNE
    pub const HANDLE_SIZE: f64 = 8.0; // TUNE
    pub const GRIP_TOLERANCE: f64 = 6.0;
    pub const READOUT_FONT: f64 = 12.0; // TUNE
    pub const TOOLBAR_TOP: f64 = 16.0; // TUNE
    pub const TOOLBAR_PAD: f64 = 4.0; // TUNE
    pub const TOOLBAR_RADIUS: f64 = 8.0; // TUNE
    pub const BUTTON: f64 = 40.0; // TUNE
    pub const BUTTON_GAP: f64 = 4.0; // TUNE
    pub const BUTTON_RADIUS: f64 = 4.0; // TUNE
    pub const SEPARATOR_SPACE: f64 = 13.0; // TUNE
    pub const GLYPH_SIZE: f64 = 16.0; // TUNE
    pub const TOOLBAR_BG_DARK: u32 = 0x2C2C2C; // TUNE
    pub const TOOLBAR_BG_LIGHT: u32 = 0xF9F9F9; // TUNE
    pub const TOOLBAR_STROKE_DARK: u32 = 0x3D3D3D; // TUNE
    pub const TOOLBAR_STROKE_LIGHT: u32 = 0xE5E5E5; // TUNE
    pub const BUTTON_HOVER_DARK: u32 = 0x383838; // TUNE
    pub const BUTTON_HOVER_LIGHT: u32 = 0xEDEDED; // TUNE
    pub const BUTTON_SELECTED_DARK: u32 = 0x3A3A3A; // TUNE
    pub const BUTTON_SELECTED_LIGHT: u32 = 0xE9E9E9; // TUNE
}
