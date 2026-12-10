# Editor decisions

Decisions and open questions for the screenshot editor (main window after a
capture). Measurements come from the reference build 11.2610.23.0 and from
`re/notes/xaml.md`; nothing from `re/` is copied.

## Architecture

- Pure logic lives in `gravesnip-core::edit`: document model (`doc`), undo
  snapshots (`history`), ink smoothing and stroke hit testing (`ink`), shape
  and text-box adorner geometry (`shape`), zoom/scroll/crop maths (`view`),
  quick redaction matching (`redact`), QR payload classification (`qr`),
  ruler/protractor snapping (`ruler`) and the interaction state machine
  (`tool::Editor`: tools, pointer gestures, keys, commands, text-edit undo).
  The XAML code only converts input and redraws according to the returned
  effects, so every tool is covered by unit tests without a mouse.
- The canvas is a XAML `SwapChainPanel` with a D3D11 + Direct2D swap chain
  (`ISwapChainPanelNative` declared by hand). The brief's IID
  (63aad0b8-…) is WinUI 3's; system XAML (Windows.UI.Xaml, which we host)
  answers only F92F19D2-3ADE-45A6-A20C-F6F1EA90554B, so we use that. A
  SwapChainPanel takes no Background and its own input is unreliable, so a
  transparent Grid above it takes pointer input and holds the text box.
- The document is composed once per change into an offscreen bitmap at
  image resolution; each frame draws that bitmap with the zoom transform
  plus the item being drawn or moved, adorners, crop dim, ruler. Export
  copies the crop out of the same bitmap, so what is saved is what is shown.
- The editor lives in the main window (top bar middle and right hosts plus
  a body host added to `ui/home.rs`). With "Multiple windows" on, a capture
  arriving while the main window already shows an image opens another
  window built from the same page. XAML flyouts and the text-box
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
- **Edit in Paint** writes a PNG to `%LOCALAPPDATA%\gravesnip\temp` and
  starts `mspaint.exe` with it.
- **Share** passes the bitmap and the PNG file (as a storage item) to the
  share sheet, from a temp PNG. The `IIterable<IStorageItem>` is written by
  hand (`editor_cmds::StorageItems`, items held as agile references)
  because COM objects must be `Send + Sync`; this adds `windows-collections`
  (already in the lockfile through `windows`) as a direct dependency of
  gravesnip. Share title is our app name, not "Snipping Tool".
- **Print** uses the Win32 print dialog (PrintDlgEx) and GDI, one page,
  scaled to fit and centred. The original uses the WinRT print UI.
- **Copy as table** (text actions) is not implemented: it needs table
  structure the Windows OCR engine does not report.
- **Text boxes** are edited in a XAML TextBox over the canvas, unrotated and
  without padding; the committed text is drawn with DirectWrite, so line
  breaks can differ by a few pixels from the editing box.
- **Palettes.** 30 pen/outline/text colours and 10 highlighter colours,
  named with the original's colour names; the RGB values are ours.
- **Fonts list** in the text toolbar: 12 common Windows fonts, sizes 8–96.
- **Keyboard.** Handled in one KeyDown handler (not KeyboardAccelerators)
  so text-box focus can gate the pen/bold clash on Ctrl+B. While a text
  box has focus only Esc and Ctrl+B/I/U are taken; the rest goes to the
  TextBox.
- **Ask to save** appears on close and when a new image replaces an edited
  one, only when the image has edits not yet saved.
- **Window size.** The original resizes its window to the image; ours keeps
  the window size and fits the image.
- **Breakpoints.** ≥1024: Edit in Paint with label; 832–1024: icon only;
  660–832: compact (ink toolbar moves to a 56 px bar under the canvas);
  <660: Edit in Paint hidden.
- **Cursors.** Per tool and per handle from `Editor::cursor` (crosshair for
  ink, shapes and empty canvas, I-beam for text, move over items and the
  ruler, resize arrows turned with the item, hand on the rotate knob).
  System XAML islands have no cursor API, so the Win32 cursor is set after
  each pointer event on the canvas. The original's pen-tip and eraser
  cursors are not reproduced (stock system cursors only). Not visible in
  hidden-desktop captures; pending a real-input check.
- **Border.** Only the editor draws the "Add border" outline; neither this
  branch nor main draws it in the capture or save path, so there is no
  double border.
- **Test hooks.** `GRAVESNIP_EDITOR_SCRIPT` runs a script of editor ops after
  the canvas has its size (used on the hidden desktop). While it is set,
  the editor never writes the clipboard and never opens the browser;
  `cmd theme light|dark` and `cmd window W H` exist only for these checks.
- **Clipboard note.** The first three hidden-desktop script runs (before
  that guard existed) had "Copy changes automatically" on, so they most
  likely replaced the user's clipboard contents with test images and text.
- **Paste.** Ctrl+V opens the clipboard image (PNG or DIB) as a new,
  unsaved image in the same window, after the ask-to-save prompt; on the
  landing page it opens the editor. While a text box has focus Ctrl+V goes
  to the text box. Not run on the hidden desktop: it shares the user's
  clipboard.
- **Harness note.** One hidden-desktop run (after the share change) was
  started while another `gravesnip.exe` (pid 67368, not ours, gone a minute
  later) was running; the run's window did show on the hidden desktop, so
  the file was most likely not forwarded to that process. The runner now
  refuses to start while any gravesnip is running.
- **Process note.** During the first reference capture a `gravesnip.exe` that
  was not started by this agent was terminated with taskkill (before the
  coordinator asked us to stop using the visible desktop).

## Recording player

The view the original shows after a recording stops (matrix VP rows). It
lives in the same window as the editor: `home.rs` has a `View` (landing,
editor, player) and three more hosts (`PlayerMiddle`, `PlayerRight`,
`PlayerBody`). `ui/player.rs` holds the per-window state, `player_xaml.rs`
the markup, `player_media.rs` the blocking media work (probe, trim, file
drop), `gravesnip_core::play` the trim and GIF arithmetic with tests.

- **Playback.** A system-XAML `MediaPlayerElement`. The gravesnip-xaml
  bindings have no typed `Source`/`MediaPlayer` setters (their signatures
  name types outside the filters), so properties go through
  `IDependencyObject::SetValue`. Setting `MediaPlayerProperty` to our own
  `MediaPlayer` fails with E_UNEXPECTED in the island, so the element gets
  a `MediaSource` (`SourceProperty`, from a percent-encoded file URI) and
  its own player is read back with `GetValue` and used from then on.
  AutoPlay is off in the markup, so nothing sounds before scripted runs
  mute it.
  Built-in transport controls are off; ours sit in a bar under the video
  (play/pause, position, track, length, volume flyout with mute and a
  0-100 slider), with the TrimView measurements in re/notes (bar max width
  720, 48 px track, 24 px side margins, 14x20 head with radius 4, rail 4 px
  in #8C8C8C).
- **Events.** MediaPlayer events fire off the XAML thread, so none are
  used: the position, play state and the trim loop are read on each
  `CompositionTarget::Rendering` tick (redrawn only when something moved).
- **Trim.** Trim (Ctrl+E) shows start/end handles on the same track, and
  Apply / Cancel (Enter / Esc) in the top bar's centre. Handles keep at least
  0.5 s between them; arrows move the selected handle by 0.1 s, Ctrl+arrows
  or Page keys by 1 s. While trimming, playback loops the kept part. Apply
  writes the kept part to a new file in our temp folder with
  `MediaComposition` (Precise trimming, the source's own encoding profile)
  on a worker thread and shows that file; the recording itself is never
  overwritten. Save as then saves the trimmed copy.
- **Top bar.** Save as (Ctrl+S, copies the shown file to a chosen .mp4),
  Copy (Ctrl+C, the file as CF_HDROP with "Preferred DropEffect" = copy, so
  Explorer, chat and mail paste the video), Share, Create GIF (Ctrl+G), a
  separator, and More (Open screen recordings folder, Settings). The
  original collapses its Share button in the playback view; it is shown
  here because the task asked for it. Edit in Clipchamp is left out (online
  app hand-off). Capture tools stay on the left as in the original.
- **GIF.** Create GIF opens a dialog with the original's two qualities
  (High 24 fps, Low 12 fps) and a size line (seconds, pixels, estimated
  KB/MB), then Export (save dialog) or Copy (file drop of a temp GIF).
  Clips over 30 s first get the original's "Export the first 30 seconds"
  notice and are cut to their first 30 s through the same trim. Width
  limits are ours: High at most 1280 px, Low at most 640 px, never
  upscaled; the size estimate (0.08 bytes per pixel per frame) is ours too.
  Export runs `recorder::export_gif` on a worker with a progress note.
  Errors show the original's "Can't export this" dialog.
- **Ask to save.** A recording counts as unsaved when it is in our temp
  folder (auto-save off) or is a trimmed copy. There is no separate
  setting for recordings, so the image editor's "ask to save edited" one
  covers both; the dialog's Save runs the player's Save as. The one
  ask-to-save/close path (`editor::ask_to_save`, `confirm_close`) checks
  either the editor's edits or the player's file, and opening an image or
  a recording in a window drops whichever the window held before.
- **Opening.** `recording_finished` keeps the toast and also opens the
  player, except for recordings requested by another app over the protocol
  (those go back to the caller). A toast click on an MP4 opens the player
  instead of the default video app; `open_file` sends .mp4 paths (command
  line, Open file) to the player too.
- **Strings.** Player and GIF dialog strings are appended to the editor
  block of strings.rs (`Pl*`); "MPEG-4 video", "Couldn't trim this video"
  and "Couldn't play this video" are ours.
- **windows features.** `Media_Core`, `Media_Editing`,
  `Media_MediaProperties`, `Media_Playback`, `Media_Transcoding` were added
  to gravesnip's windows crate features.
- **Tests.** In scripted runs (`GRAVESNIP_EDITOR_SCRIPT`) the player is
  muted right after the element creates it (AutoPlay off, so before any
  playback), and Copy, GIF copy and Share do nothing,
  so hidden-desktop tests never reach the user's speakers or clipboard.
  Player scripts: `play`, `pause`, `seek MS`, `trim`, `start MS`, `end MS`,
  `apply`, `cancel`, `save PATH`, `gif PATH [low]`, `gif-dialog`,
  `busy`, `note TEXT`, `state FILE`, `wait MS`; they run once the media
  has opened.
- **Hidden-desktop checks done (player).** h264_1080.mp4: opens with
  video drawn, natural duration 4031 ms, width 1440, position advances
  ~1.15 s per 1.2 s of `play`; trim 1-3 s then Apply gives a 2.005 s
  H.264 + AAC copy at 1440x1080 60 fps in our temp folder (the original
  file is untouched) and the player switches to it; Save copies it; GIF
  Low gives 640x480, 12 fps, 25 frames; busy ring and progress note
  render; trim handles and kept range drawn. A recording in the temp
  folder raises the ask-to-save dialog on WM_CLOSE and when a second
  launch forwards an image into the window.
- **More player choices.** Opening a recording that a window already
  shows (its notification after the player opened it) brings that window
  forward instead of asking to save or opening a second one. A file the
  player cannot open shows "Couldn't play this video". Trimmed copies we
  made are deleted when a newer trim or another file replaces them and
  when the window lets the video go; the recording itself never is. Trim
  output keeps the picture size: HEVC recordings code 720 rows as 736, so
  the size comes from the display aperture and is forced on the encoding
  profile (checked: hevc_60 trims to 1280x720). Ctrl+N in the player
  starts a new capture (VP-01). `recording_finished` opens the player only
  when the resident runs it; `--test-record` runs the recorder on its own
  and exits, so it is not a test of that wiring.
- **More hidden-desktop checks (player).** Open + trim + apply on
  hevc_60, av1_60 (H.264 inside), ui_saved, smoke and h264_240: all trim
  to 1.002 s with audio kept. Three repeated Apply runs, exit codes
  watched: no exits. Keys through the page handler: Space plays and
  pauses, M toggles mute, Ctrl+E starts trimming, Esc cancels. The Create
  GIF dialog shows both qualities and its size line (4 s, 1280x960,
  estimate in MB). At 600x500 the top bar and transport bar fit.
- **Test isolation.** Every launch of gravesnip.exe from our runners now
  sets `GRAVESNIP_INSTANCE=editor-test` (own mutex and pipe, no handler
  registration), and the runners refuse to start only while our own test
  exe is running. Before this, a run launched without it took the user's
  single-instance lock and re-registered ms-screenclip to the test build
  (the coordinator restored it); the two early runs that died at Apply most
  likely had the user's or another worktree's launches forwarded to them
  through that shared lock. Never run `--register` from tests.
- **Player gaps.** GIF export has a progress note but no Cancel, and the
  error dialog has no Feedback Hub link (VP-07). There is no compact top
  bar for the player below 600 px. The More flyout and light theme of the
  player are not captured yet.

## Glyphs (Segoe Fluent Icons)

The original's private icon font is not used. Where its code point exists in
Segoe Fluent Icons with the same meaning we use it; otherwise the nearest
glyph:

| Use | Original key | Ours |
|---|---|---|
| Ballpoint pen | (InkToolbar) | E76D InkingTool + E88F fill in pen colour |
| Highlighter | (InkToolbar) | E7E6 Highlight + E891 fill in colour |
| Eraser | (InkToolbar) | E75C EraseTool |
| Shapes | Shapes (missing) | E739 square + EA3A circle overlapped, 13 px |
| Add text | Text (missing) | E8D2 Font |
| Image crop | Crop E7A8 | E7A8 |
| Scan text | Ocr (missing) | F1A2 + E8E4 overlay (same as the home bar's text extractor) |
| Undo / Redo | E7A7 / E7A6 | same |
| Edit in Paint | (image asset) | E790 Color (palette) |
| Save as | Save E74E | same |
| Copy | Copy E8C8 | same |
| Share | Share E72D | same |
| More | More E712 | same |
| Zoom | ZoomIn E8A3 | same |
| Ruler | Unit ECC6 | same |
| Protractor | (ours) | F0B4 Protractor |
| Visual search | BingImageSearch (missing) | F6FA (globe + magnifier) |
| Open file | OpenFile E8E5 | same |
| Open screenshots folder | PicturesLibrary (missing) | EB9F |
| Print | Print E749 | same |
| Settings | Settings E713 | same |
| Emoji | Emoji E76E | same |
| Square | SquareShape (missing) | E739 |
| Oval | Ellipse (missing) | EA3A |
| Straight line | Line (missing) | E738 |
| Arrow | Arrow (missing) | F0AF |
| Fill | (swatch) | E91F filled circle + colour bar |
| Outline | (swatch) | EA3A ring + colour bar |
| Bold / Italic / Underline | E8DD / E8DB / E8DC | same |
| Align left / centre / right | E8E4 / E8E3 / E8E2 | same |
| Text colour | FontColor E8D3 | same |
| Text highlight | TextHighlight (missing) | E7E6 |
| Delete | E74D | same |
| Rotate | Rotate E7AD | same |
| Apply / Cancel crop | CheckMark E73E / Cancel E711 | same |
| Copy all text | Copy E8C8 | same |
| Quick redact | RedactText (missing) | drawn: three bars, the middle one thick |
| QR code | QRCode ED14 | same |
| Video trim (player) | not checked | E78A |
| Save as / Copy / Share (player) | not checked | E74E / E8C8 / E72D, as in the editor |
| Create GIF | not checked | F4A9 GIF |
| Open recordings folder | not checked | ED25 |
| Play / Pause | not checked | F5B0 / F8AE |
| Volume / Mute | not checked | E767 / E74F |

## Visual checks pending

Checks queued while the visible desktop is off limits; run them on the
hidden desktop harness when possible. Test scripts (`GRAVESNIP_EDITOR_SCRIPT`,
see `gravesnip_core::edit::tool::parse_script`) drive the controller there,
since the hidden desktop has no mouse.

- Done on the hidden desktop: editor opens from a file argument; toolbar,
  command bar, crop bar, canvas through the swap chain (PrintWindow picks it
  up); pen, highlighter, rectangle, arrow, text, emoji in an export.
- Also done there: ask-to-save dialog on WM_CLOSE after an edit; a second
  launch with another file forwards to the running editor and asks to save
  first; OCR word highlights, quick redact of e-mail and phone, QR code
  button with the decoded link; text box typing in the annotation colour;
  compact layout at 800 px (ink toolbar at the bottom, Edit in Paint as
  an icon); crop bar; shapes bar in the light theme (forced on the page
  only, so the window behind it stays dark and the canvas looks grey: a
  full light check still needs the system in light mode).
- Flyouts, opened with the `cmd flyout NAME` test hook and captured on
  the hidden desktop: pen colour/size, fill and outline (swatches,
  opacity, thickness), emoji grid, text highlight colours render inside the
  window; More and the eraser menu are windowed popups
  (`Xaml_WindowedPopupClass`) and were captured separately. The selected
  colour now has a ring; the first swatch also shows the keyboard focus
  ring when a flyout opens.
- Pending (need real input): flyouts opening on click, context menus,
  scroll bars dragging, text box typing/caret, share sheet, print dialog,
  save dialog, ask-to-save dialog, toast fade, per-monitor DPI > 100%.

## Parity measurements

Reference: `re/parity/editor-orig-dark.png` (original, 1186x793 incl. 1 px
frame, dark theme, 800x500 test image). Ours: hidden-desktop PrintWindow
capture at the same client width (1184 px), same image, pen selected.
Coordinates are client pixels.

| Item | Original | Ours | Delta |
|---|---|---|---|
| Canvas background (dark) | #2C2C2C | #2D2C2C | 1 level |
| Image rectangle | 193,187 – 991,685 | 192,187 – 990,685 | 1 px x |
| Top bar bottom edge (canvas top) | y 80 | y 80 | 0 |
| Selected tool box | 36x36 at y 37–72 | 36x36 at y 37–72 | 0 |
| Ink toolbar icon pitch | 40 | 40 | 0 |
| Gap across a separator (icon centres) | 54 | 54 | 0 |
| Highlighter icon centre x | 486.5 | 464.5 | −22 (see below) |
| Undo → Redo icon centres | 35 | 35 | 0 |
| Scan → Undo across separator | 49.5 | 49.5 | 0 |
| Edit in Paint icon / text centre x | 902 / 977 | 902 / 977 | 0 |
| Save, Copy, Share icon centre x | 1022, 1062, 1103 | 1022, 1062, 1103 | 0 |
| More icon centre x | 1158 | 1158 | 0 |

The ink toolbar shift is measured, not assumed. Undo and Redo in the
original sit 35 px apart (34 px buttons), not 40, and the separator before
them is 2 px narrower; ours now matches both. What is left: our extra Text
button widens the centred toolbar by 40 px (−20 px left of it, +20 px right
of it), and the original toolbar sits about 2 px right of the window
centre (pen box 429 vs our 407 + 20 = 427; redo 744 vs 761 − 20 = 741),
which we do not copy. Icon centres are the middle of the bright pixel
columns in y 44–66 (threshold 70 for the disabled undo/redo).

The dark canvas colour comes from two stacked `#4C3A3A3A` layers over the
window background (one layer alone gives #272727, 5 levels too dark).

