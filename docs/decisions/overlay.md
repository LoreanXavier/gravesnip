# Capture overlay: decisions and open questions

Newest at the bottom of each section.

## Decisions

- **Capture feedback.** After a snip, the overlay passes the outcome to the resident window before it paints any animation frame. The clipboard is set from that message, which is handled before WM_PAINT and WM_TIMER. The overlay then plays the original's storyboards from re/notes/xaml.md 4.4 and closes:
  - **Rectangle, window and freeform** use "screenshot taken": the accent flash goes from 0.4 to 0 and the white 4 DIP outline from 1 to 0, both linearly over 100 ms. The dim goes from 1 to 0 over 200 ms. A freeform snip instead fades its accent fill from 0.4 to 0 over 200 ms.
  - **Full screen** uses "snapshot taken": the flash goes 0 → 0.4 → 0 and the outline 0 → 1 → 0, peaking at 167 ms of 300 ms.
  - **Toolbar.** In both cases the toolbar slides up 72 DIP (spline 1,0 1,1, 167 ms). It stays fully opaque until 50 ms, then fades to 0 by 250 ms.
  - **Input and new activations.** Input is ignored while the animation plays. A new activation replaces the animating overlay at once.
  - **Guess.** The XAML does not say which storyboard the original plays for which mode, so this mapping is ours.
- **Excluded from capture.** The overlay keeps `WDA_EXCLUDEFROMCAPTURE`, so the flash and the dim never end up in a capture. The original's overlay can be captured; ours deliberately cannot. A consequence: reference captures of our overlay come from the offscreen render dumps (see Test hooks), not from screen grabs.
- **Dim colour.** The dim is now the original's SmokeOverlayBrush, #99000000, which is alpha 0.6. It was 0.5 before.
- **Pixel tests.** PrintWindow on the hidden test desktop returns black for the overlay, whether or not the overlay is excluded from capture: the Direct2D HWND target does not render there. Visual checks therefore use the offscreen dump (same `render` function, software D2D target on a WIC bitmap).
- **Quick markup (MK-01, MK-02, MK-04, MK-08).**
  - The accent toggle sits after the mode dropdown on the capture bar; Ctrl+E toggles it while selecting. Its state persists in our own `overlay.json` (next to the app settings, which stay untouched), as the original persists its own.
  - Off: unchanged, mouse-up captures at once. On: mouse-up (or a click in window / full screen mode) keeps the selection with its eight handles and shows the floating bar under it (above it if there is no room, inside the bottom edge for a full-monitor selection). Dragging an edge or corner resizes; dragging outside starts a new selection and keeps the ink.
  - Floating bar, in the original's order: Capture split button | Share | pen, highlighter, stroke eraser, shapes, text | undo, redo | discard. The original's Visual search and Copilot buttons in the share group are left out (they need online services).
  - Clicking the active pen or highlighter again opens its flyout: ten colours (six for the highlighter, our own palette; the original uses the system InkToolbar palette) and a size slider (pen 1-24 DIP, default 2; highlighter 4-40, default 12; TUNE). Colour and size persist.
  - Keys while marking up: Enter or Ctrl+Enter captures, Esc closes an open menu first and otherwise discards, Ctrl+B pen, Ctrl+H highlighter, Ctrl+E eraser, Ctrl+Z / Ctrl+Y undo / redo.
  - Capture flattens the ink into the cropped frame with a software Direct2D target (the same drawing code as the screen) and hands it to the resident window like any snip, so the clipboard path and the capture animation are unchanged.
  - Freeform mode ignores the toggle and captures at once (ours; unknown what the original does).
  - Split menu (MK-05): "Save to" (Ctrl+S) closes the overlay without the capture animation, skips the clipboard, auto-save and notification, and opens our own Save As dialog (PNG, JPG, GIF; starts in the screenshots folder with the usual "Screenshot <date> <time>.png" name) on its own thread. "Copy only" (Ctrl+C) puts the image on the clipboard and skips auto-save and the notification. A launch-API caller still gets its answer in both cases. Whether the original's "Save to" also copies is unknown; ours does not.
  - Share (MK-06): closes the overlay without the capture animation, skips the clipboard, auto-save and notification, writes the snip to `%LOCALAPPDATA%\snip-rs\share\<ms>\Screenshot <date> <time>.png` (the previous share folder is deleted first) and opens the Windows share sheet via `IDataTransferManagerInterop`, anchored to an invisible 1 px tool window at the selection's centre (the overlay is gone by then). The data package carries the title and the image as a bitmap only. The original very likely also shares it as a file; building an `IIterable<IStorageItem>` needs either a `windows` feature we do not enable (`Storage_Search`, for `StorageFolder`) or a hand-written iterable, so that is left for later. Apps that only take files may not be offered. If preparing the share fails, the snip takes the normal path (clipboard, auto-save, notification) so it is not lost. Untested so far: `ShowShareUIForWindow` itself, since the sheet is shell UI that could appear on the interactive desktop.
  - Teaching tip: the original's `LiveAnnotationModeTeachingTip` (title "Annotate live on your screen", subtitle "Quick markup lets you draw on your screen in real time.", close button "Got it", placement Bottom, no light dismiss) shows under the Quick markup toggle until "Got it" is pressed or quick markup is toggled once; `markup_tip_done` in overlay.json remembers it. When the original first shows it is not known; ours shows on the first snip overlay. Drawn as a 320 DIP flyout with an 8 DIP tail, 12 DIP padding, a semibold title, the subtitle and a full-width standard button; colours from our flyout palette (approximation). The tip hides while a menu is open (the mode menu drops into the same spot). `SNIP_RS_NO_TIPS` suppresses it; `hidden-snip.ps1` sets it unless `-Tips` is given.
  - Text (MK-07), the original's `TextButton` ("Add text") and `TextEditToolbar`:
    - While the text tool is on, a text edit bar sits 8 DIP under the markup bar (above it when there is no room): Font (170 wide), Font size (68), Bold, Italic, Underline, Align text, Text color, Text highlight color. Bold, italic and underline also on Ctrl+B / Ctrl+I / Ctrl+U while typing (as the original's tooltips say).
    - Click in the selection: a new box with the caret line centred on the click and the "Add text" placeholder; click an existing box to edit it again (caret where clicked); click inside the box being edited to move the caret. Typing comes through WM_CHAR; Enter is a new line; Backspace, Delete, Left, Right, Home, End work. Esc ends typing (a second Esc cancels the overlay). Switching tools, Undo/Redo, capturing or clicking outside ends it too. An emptied box is removed.
    - A finished box is one ink item: eraser removes it, undo/redo cover adding, editing (one step per edit session) and removing; it is flattened into the capture like the other ink.
    - Approximations: formatting applies to the whole box (the original's rich edit box formats ranges); boxes do not wrap, have no resize or move handles and no rotation (the original's TextEdit* narrator strings show it supports moving, resizing and rotating); no text selection, Up/Down or caret blink. The font list is a fixed set of 12 common Windows families filtered to those installed (the original lists all installed fonts); sizes 8 to 72; default Segoe UI 20, black, no highlight (the original's defaults are not known). Text colours are the pen palette; highlight colours are the highlighter palette plus "none". The format bar shows every control (the original collapses B/I/U and alignment into a "Format text" drop-down when narrow).
    - Glyphs: the original's TextGlyph F1B2, TextHighlightGlyph F1C1 / F326 and FontColorSwatchGlyph F4ED are not in Segoe Fluent Icons: E8D2 (Font) for the tool, E7E6 for the highlight, and a drawn colour bar for the swatch; Bold E8DD, Italic E8DB, Underline E8DC, align E8E4 / E8E3 / E8E2 and FontColor E8D3 are the original's code points.
    - Settings persist in overlay.json (`text_*`).
- **Mode dropdown.** The four mode buttons are replaced by the original's 56 DIP combo (current mode glyph + chevron) and a menu with Rectangle, Window, Full screen and Freeform.
- **Glyphs.** The original's icon font code points are used where Segoe Fluent Icons has them; a unit test checks every glyph we use against the font's cmap. Where the font lacks the code point, the nearest glyph by shape (masks compared with IoU, then picked by eye) is used:

  | Symbol | Original | Ours |
  | --- | --- | --- |
  | Camera, Video, Rectangle, Freeform, Window | E722, E714, F407, F408, F7ED | same |
  | Full screen | E9A6 | same (was E740) |
  | Close, Back, Copy, More, Share | E711, E72B, E8C8, E712, E72D | same |
  | Eyedropper, Text select | EF3C, F683 | same |
  | Pen, Highlighter, Stroke eraser | E76D, E7E6, ED60 | same |
  | Undo, Redo, Delete, Save, Chevron | E7A7, E7A6, E74D, E74E, E70D | same |
  | Quick markup (picture with pen) | EF77 | E8B9 (picture) |
  | Add text (quick markup) | F1B2 | E8D2 (Font) |
  | Shapes | EC7C | F5ED (rounded square) |
  | Square, Oval | F1A6, F4FB | E739, EA3A |
  | Straight line | F4FC | E738 (horizontal line) |
  | Arrow | F2BD | EA4F (arrow up-left) |

- **Colour picker (CP).** The eyedropper button on the capture bar swaps it for the original's colour picker bar: Back | format dropdown (HEX, RGB, HSL) | Cancel. The frozen frame is shown undimmed (ours: a dim would change what you see while picking). A 92 DIP magnifier (11 x 11 frame pixels, centre pixel outlined) and an inspector with a 32 DIP swatch and the value follow the pointer, flipping at screen edges. A click copies the value as text and shows "Color copied" under the bar; the overlay stays open for more picks (ours; the original's behaviour after a pick was not observed). The format persists.
- **Text extractor (TX).** The text button swaps the bar for Back | Copy all text | More options | Cancel and shows "Draw a region to copy text". Drawing a rectangle runs Windows OCR on a worker thread (the watchdog needs the UI thread free); the result comes back as a posted message. Everything in the area but the recognised words is masked with TextActionsMaskFillBrush. Dragging across words selects them (accent highlight) and the button then reads "Copy selected text"; Ctrl+A selects all, Ctrl+C copies. More options has "Automatically copy text" and "Remove line breaks", both persisted. Regions under 16 DIP show "This region is too small to scan for text"; no words gives "There was no text detected". Lines are joined with CRLF, or spaces with line breaks removed.
- **Toasts.** Confirmations and errors are an InfoBar-like box centred under the bar for 3 s (check, info or error glyph).
- **Keyboard.** From the original's narrator strings (KeyboardStart / KeyboardSelecting / KeyboardReady, Center/TopLeftSelectionAutomationName):
  - Tab / Shift+Tab move focus through the canvas and every enabled bar button in bar order (capture or tool bar, then the markup bar, then the text edit bar), wrapping. The focused button shows the two-ring focus visual; Left/Right move between buttons; Enter or Space presses it. A menu opened this way highlights its current entry; Up/Down move, Enter/Space pick, Esc closes, Tab closes and moves on. A mouse press or move ends keyboard focus.
  - Canvas, rectangle snip and text extractor: arrow keys move a keyboard pointer (1 px, Ctrl 10 px; our step), drawn as our own crosshair because the system cursor is left alone; Enter or Space starts selecting at it; arrows then grow the area, with the size readout; Enter takes it (snips, enters quick markup, or scans for text); Space starts again at the pointer; Tab cancels; Esc closes. Colour picker: arrows move the magnifier, Enter or Space copies.
  - With a selection (quick markup, recording): arrows move it, Shift+arrows resize it from the bottom-right corner, Ctrl for 10 px; Enter captures as before.
  - Not covered: window mode (no keyboard window cycling), freeform, the pen/highlighter colour flyouts (mouse only), keyboard moving of ink.
- **Text extractor from the home window.** `--text` (the home window's Text extractor button) opens the overlay straight in the text extractor with its hint, as the original's button does (`Request::text_extractor`). The unused `Outcome::TextExtract` is gone; `editor::open_frame` has no caller left and carries `#[allow(dead_code)]`.
- **Tooltips.** Every bar button shows the original's tooltip text (resource names: CropModeTooltip's neighbour snippingModeDropdown/ToolTipService/ToolTip "Snipping area", CloseScreenshotOverlayToolbarTooltip, Overlay/BackButton, ColorPicker/FormatDropdown, TextExtractor/CancelButton, UndoButton, RedoButton, DeleteButton, ShareButtonTooltip, ShapesButtonTooltip, TextButtonTooltip, FontFamilyButtonTooltip, FontSizeButtonTooltip, Bold/Italic/UnderlineButtonTooltipAppButton, AlignmentButtonTooltip, TextColorButtonTooltip, TextBackgroundColorButtonTooltip; pen, highlighter and eraser use the InkToolbar's own names). Shown after the system mouse hover time (SPI_GETMOUSEHOVERTIME, 400 ms by default; the XAML ToolTip's exact delay was not measured), centred 12 DIP under the button (Placement Bottom), above it when there is no room; hidden on press or when the pointer leaves. 12 px Segoe UI Variable, padding 8 / 5, flyout colours. No tooltip on the snip/record switch or the Capture chevron (the original has none there). The quick-markup toggle and the text-extractor Copy and More options tooltips are empty in the en-US resources we read, so we use "Quick markup (Ctrl + E)", "Copy all text in the selected area" and "More options" (logged under open questions).
- **Multi-monitor and mixed DPI** (checked on the hidden desktop with `SNIP_RS_TEST_MONITORS` and `tests/overlay/multimon.ps1`; this machine has one display). Layout: primary 2560x1440, 1920x1080 to its right and 180 px lower, 1280x1024 to its left (negative x), at 96/144/120 dpi and again with the primary at 144.
  - One overlay window per monitor; the capture bar, its menus and tooltips sit on the primary only, scaled by the primary's DPI. The markup bar, text edit bar and tooltips follow the selection's monitor and use that monitor's DPI (60 px buttons at 150 %).
  - A drag across the seam is one selection and one image (1000x300 from 96 % into 150 %, both halves' pixels right). Each window draws its part of the border at its own scale, so the dashed line is 2 px on one side of the seam and 3 px on the other, edges aligned; the original runs one XAML window per monitor too, so we expect the same, not measured.
  - Snips on the negative-x monitor come out right (800x600).
  - Full screen takes the whole virtual desktop (5760x1440); places no monitor covers are white, like outside a freeform snip. Whether the original fills them white or black was not measured.
- **Display changes while the overlay is open.** WM_DISPLAYCHANGE or WM_DPICHANGED on any overlay window (a monitor added, removed, moved or rescaled) closes the overlay with `Outcome::DisplayChanged`, since the frozen frames and window rects no longer match the screen; selection, ink and text in progress are dropped. An API caller gets Cancelled. Any other snip (hotkey, home window, shell URI) opens again 500 ms later on a fresh capture with the same request (mode, kind, text extractor). During the capture animation the message is ignored: the outcome is already delivered. The original: SnippingTool.exe carries a "DisplayChanged" string next to its overlay's "Canceled" and activation strings, which suggests it also dismisses the overlay as cancelled; whether it reopens could not be determined without the visible desktop. Checked on the hidden desktop by posting WM_DISPLAYCHANGE mid-drag: the overlay closed, a new one opened (two `overlay_shown`, one `overlay_display_changed` metric), and the next snip came out 400x300. WM_DISPLAYCHANGE in quick markup with ink tools up also closed and reopened. WM_DPICHANGED cannot be posted across processes (PostMessage fails with 1159, ERROR_MESSAGE_SYNC_ONLY), so it is untested live; it shares the same code path. It cannot fire on our own windows at open: each overlay window is created directly at its monitor's rect and never moved (restart uses SWP_NOMOVE | SWP_NOSIZE), and the handler needs the overlay state, which is set after creation.

## Test hooks (outside the overlay's own files)

All are environment variables and do nothing unless set.

- `SNIP_RS_TEST_FRAME=<image>` (capture.rs): the frozen frame comes from this image instead of the screen, because WGC and DXGI see nothing on a hidden desktop. The image is decoded once and cached.
- `SNIP_RS_INSTANCE=<name>` (instance.rs, app.rs): runs a separate resident with its own mutex and pipe. A test instance does not touch the handler registration, the sign-in entry or the first-run prompt.
- `SNIP_RS_TEST_QUIET=1` (app.rs): no clipboard, no auto-save, no toast, and no `clipboard_set` metric, because nothing was copied. The clipboard belongs to the window station, so a hidden desktop shares it with the user.
- `SNIP_RS_TEST_DUMP=<dir>` (overlay):
  - writes the capture animation at t = 0, 50, 100, 167, 250 and 300 ms as `anim-<monitor>-<ms>.png`;
  - writes the current state as `state-<n>-<monitor>.png` when the overlay window receives WM_APP+77 with wParam n.
- `SNIP_RS_NO_ANIM=1`: closes the overlay at once, without the animation.
- `SNIP_RS_TEST_CAPTURABLE=1`: drops the capture exclusion. Used only for the PrintWindow experiment above.
- `tests/overlay/hidden-snip.ps1` drives all of this on the hidden desktop with posted mouse and key messages.
- With `SNIP_RS_TEST_DUMP`, the image an outcome would put on the clipboard is also written as `outcome.png`.
- `SNIP_RS_INSTANCE` also gives the overlay its own `overlay.<name>.json`, so test runs never change the user's quick markup state.
- `hidden-snip.ps1` step `type,<text>` posts WM_CHAR for each character.
- `SNIP_RS_TEST_SAVE_TO=<path>`: "Save to" writes there without showing the dialog (a dialog on the hidden desktop would wait forever).
- `SNIP_RS_TEST_SHARE=<file>`: "Share" does everything except `ShowShareUIForWindow` (shell UI that could show on the interactive desktop) and writes the shared PNG's path to `<file>`. Works with `SNIP_RS_TEST_QUIET`.
- With `SNIP_RS_TEST_QUIET`, text the colour picker or text extractor would copy goes to `copied.txt` in the dump folder instead of the clipboard.
- `SNIP_RS_TEST_MONITORS=x,y,w,h,dpi;...` (capture.rs): replaces the monitor list (physical px, first one primary) so layouts and scale factors this machine lacks can be tested. Only with `SNIP_RS_TEST_FRAME`. hidden-snip.ps1 steps `vdown/vmove/vhover/vup,x,y` take virtual-desktop coordinates (posted to the first overlay window, which maps client px through its window rect). `tests/overlay/multimon.ps1` runs the multi-monitor checks.
- With `SNIP_RS_TEST_QUIET` the resident logs a `test_clipboard_point` metric (with `qpc_ms`) where it would have set the clipboard; hidden-bugs.ps1 times mouse-up against it.
- hidden-snip.ps1 steps `msg,id` (post a message with wParam/lParam 0) and `refind` (pick up the new overlay window after a reopen).
- hidden-snip.ps1 has a `keyup,vk` step; Ctrl shortcuts are sent as `key,17;key,69;keyup,17`.

## Pending visual checks (need the visible desktop, which is off-limits while the user works)

- Reference capture of the original's overlay toolbar, its hover and pressed states, its tooltips, the W×H popup, the handles and the quick-markup floating toolbar. Store them in re/parity/overlay/, then run tests/parity/compare.py against our dumps. Not measured yet. The first attempt grabbed the wrong window: the launch went to another snip-rs resident. That image was deleted.
- The capture animation on a real screen at 60 Hz, side by side with the original.
- tests/bugs/repeat-activation.ps1 and clipboard-latency.ps1 drive the visible desktop with SendInput, so they are not run. tests/bugs/hidden-bugs.ps1 runs the same checks on the hidden desktop (see "Bug re-measurements").

## Bug re-measurements (hidden desktop, release build, 2026-12-10)

`tests/bugs/hidden-bugs.ps1`, three runs, capture animation on; `snip-rs --bench-clipboard` for the clipboard write. Limits: the frozen frame is the 2560x1440 test PNG (`SNIP_RS_TEST_FRAME`), not a WGC capture (WGC is 17.4 ms median on this machine, docs/decisions.md); input is posted to the overlay window, not SendInput; the clipboard itself is not written in these runs.

- Bug 1, repeated activation: 100 activations (new processes on the hidden desktop) in about 2000 ms with 13 or 14 Esc posted in between. In every run: 1 process and 1 overlay during, 1 process and 0 overlays after two Esc, next snip 200x120. Pass.
- Bug 2, overlay start (new process to visible overlay window, resident running): medians 51.5, 55.1 and 47.6 ms over 20 runs each (43.6 to 73.2); budget 150 ms. Cold start with no resident: 257 to 349 ms.
- Bug 2, mouse-up to the clipboard point (posted WM_LBUTTONUP to where `on_overlay_done` calls `put_image`, both QPC): 600x400 snip medians 0.73, 0.71 and 0.61 ms (20 runs each, max 1.4); full 2560x1440 snip medians 9.1, 9.7 and 5.3 ms (5 runs each, max 12.6).
- Clipboard write, 3840x2160 synthetic frame, private window station: `put_image` median 29.1 ms, max 34.3 ms over 20 runs. Full-frame 1440p snip end to end is therefore about 9.7 + under 29 ms; a 4K full-frame snip was not run (no 4K test frame), so its crop time is not measured.
- Found on the way: with `SNIP_RS_NO_ANIM=1` the clipboard point moves to about 14 ms (600x400), because `done()` then destroys the overlay windows before the resident handles the posted outcome. Only the test hook takes that path; the normal path (animation) is under 1.5 ms.
- Two runs before the script read the metrics log with a shared lock each lost one snip's measurement out of 10; none were lost in the 75 snips since.

## Open questions
- The en-US entries for LiveAnnotationModeTooltip, CopyAllTextButton/TooltipService/Tooltip and TextExtractor/OptionsButton/TooltipService/Tooltip came out empty from our string dump (possibly multi-line or set from code). Our wording for those three is a best guess.

- Which storyboard does the original play for full-screen snips? We use "snapshot taken".
- Quick markup: the selected-tool look of the ink buttons (we use a light fill, an accent pill and a bar in the ink colour), the default pen and highlighter colours and sizes, and whether the capture bar stays visible while marking up (ours stays).
