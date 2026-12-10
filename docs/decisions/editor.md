# Editor decisions

Decisions and open questions for the screenshot editor (main window after a
capture). Measurements come from the reference build 11.2610.23.0 and from
`re/notes/xaml.md`; nothing from `re/` is copied.

## Architecture

- Pure logic lives in `snip-core::edit`: document model (`doc`), undo
  snapshots (`history`), ink smoothing and stroke hit testing (`ink`), shape
  and text-box adorner geometry (`shape`), zoom/scroll/crop maths (`view`),
  quick redaction matching (`redact`) and QR payload classification (`qr`).
- The canvas is a XAML `SwapChainPanel` with a D3D11 + Direct2D swap chain
  (`ISwapChainPanelNative` declared by hand). XAML flyouts and the text-box
  editor sit above it. One renderer draws either to the swap chain (with
  zoom, adorners, crop dim) or to an offscreen bitmap that becomes a `Frame`
  for save, copy, share, print, Paint and auto-copy.
- Annotations are kept in original image pixels. Crop is a rectangle over the
  original image, so undoing a crop is a snapshot like any other edit.

## Ambiguities and choices

- **Text toggle.** The reference capture of the editor shows pen,
  highlighter, eraser, shapes, crop, scan text, undo, redo and no Text
  toggle (the original hides it through its `TextAnnotationsDisabled`
  state, probably a feature flag). The brief asks for text boxes, so ours
  shows the Text toggle after Shapes. Toolbar parity delta: one extra 40 px
  button.
- **Pen/highlighter/eraser tooltips** come from the system InkToolbar, not
  the app string table. We use the system wording ("Ballpoint pen",
  "Highlighter", "Eraser").
- **Ink.** Constant-width strokes (no pressure), centripetal Catmull-Rom
  through filtered input points. The original uses Windows Ink, whose exact
  smoothing is not reproduced.
- **Highlighter blending.** Highlighter strokes darken what is under them
  (per-channel minimum, like a marker): text stays readable and overlapping
  strokes of one colour do not build up.
- **Widths.** Pen 1–24 px, highlighter 4–40 px (our ranges).
- **Zoom steps.** 10% … 800% in fixed steps (see `view::STEPS`). On open:
  100% if the image fits, otherwise fit to window with a 24 px margin.
- **Save as types.** PNG, JPG, GIF and BMP as briefed (the feature matrix
  lists PNG/JPG/GIF for the original).
- **Protractor.** Briefed; the reference build shows only a ruler. Ours has
  a ruler with a protractor mode toggled from the ruler's own menu.
- **Visual search.** The original uploads to Bing. Ours copies the edited
  image to the clipboard and opens `https://www.bing.com/visualsearch` in the
  browser; the user pastes it. Nothing is uploaded by us.
- **Border.** "Add border to each screenshot" is applied when the editor
  receives a capture: `open_frame`, and `open_file` for files the resident
  saved for a capture (auto-saved screenshot or the temp `capture-N.png`).
  Files opened by the user never get a border.
- **Process note.** During the first reference capture a `snip-rs.exe` that
  was not started by this agent was terminated with taskkill (before the
  coordinator asked us to stop using the visible desktop).

## Glyphs (Segoe Fluent Icons)

The original's private icon font is not used. Where its code point exists in
Segoe Fluent Icons with the same meaning we use it; otherwise the nearest
glyph:

| Use | Original key | Ours |
|---|---|---|

## Visual checks pending

Checks queued while the visible desktop is off limits; run them on the
hidden desktop harness when possible.

## Parity measurements
