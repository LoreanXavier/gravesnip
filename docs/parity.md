# Pixel parity: home window and settings page

How close our main window (`crates/gravesnip/src/ui/home.rs`) and settings page (`ui/settings.rs`) come to the original Snipping Tool 11.2610.23.0, measured pixel by pixel at 100 % scale in the dark theme.

## Method

- **References.** The original's captures are kept in `re/parity/`, which is not committed. These are `main-empty-dark-100.png` (the main window in record mode) and `settings-dark-100-top/-p1/-p2/-p3.png`. Each is the window's visible frame at 1100 x 720.
- **Our captures.** `tests/parity/run-parity.ps1 -Exe <gravesnip.exe> -Ref <re/parity> -Out <dir>` captures every screen, and `-Only home,top` captures a subset. Each screen goes through `tests/harness/hidden-example.ps1`:
  - It starts a separate test resident (`GRAVESNIP_INSTANCE=parity-test`) on its own hidden desktop (`gravesnip-parity`), with its own data folder `%TEMP%\gravesnip-parity\gravesnip`. Nothing is shown on the user's screen, and the user's resident, settings and clipboard are not touched.
  - The data folder's `settings.json` is reset to the toggle states seen in the references: dark theme, "Ask to save" off. The rest are defaults.
  - `HD.CaptureFrame` sizes the window so that its visible frame (`DWMWA_EXTENDED_FRAME_BOUNDS`) is 1100 x 720. It then prints the window with PrintWindow and crops it to that frame. The invisible resize borders are 7 px left, right and bottom.
  - The old 1116 x 759 capture included those borders, so every element came out 7 px to the right. Its numbers are not comparable, and all numbers here use the cropped frame.
- **Test hooks**, both read only in tests:
  - `GRAVESNIP_TEST_HOME=record` opens the main window in the record half of the snip/record switch, as in the reference.
  - `GRAVESNIP_TEST_SCROLL=<DIP>` scrolls the settings page to that offset once it is laid out. The offset is clamped to the end of the page.
- **Scroll offsets.**
  - top: 0.
  - p1: 516. This is the original's own offset, found by matching its p1 against its top capture.
  - p2 and p3: the end of the page. The original's p2 and p3 are identical and show the bottom of its page.
  - Our page is longer, because it has extra cards (see Known differences). Below "Include system audio", p2 and p3 therefore compare different content.
- **Comparison.** `python -I tests/parity/compare.py ours.png ref.png diff.png --ignore 0,0,200,32`.
  - A pixel counts as different when its grey-level difference is above 24.
  - The ignored box is the title bar's icon and name.
  - compare.py used to read the first `--ignore` value as the diff path when no diff path was given. That is fixed.
- **Tuning.** Small helper scripts, kept outside the repository, measured each element:
  - the bright-pixel bounding box per element;
  - the best (dx, dy) shift per element;
  - the row edges of cards.
  Margins, sizes and glyphs were then set until each element matched at shift 0.

## Results (% of pixels differing)

| Screen | Before | After | After, without the 1 px window border |
|---|---|---|---|
| Home (main-empty-dark-100) | 0.64 | 0.41 | 0.14 |
| Settings top | 2.12 | 0.32 | 0.05 |
| Settings p1 (offset 516) | 3.48 | 1.14 | 0.87 |
| Settings p2 (end of page) | 3.09 | 2.89 | 2.63 |
| Settings p3 (end of page) | 3.09 | 2.89 | 2.63 |

- "Before" is the code as of 8061159, with the test hooks only.
- "Without the 1 px window border" also ignores the outermost row and column on every side; see the first known difference.
- The 24-level tolerance hides fills that are close but not equal. Before the changes, for example, the home body was 32 against the original's 39 and did not count.

## What changed

**Settings page**
- The header (back button and "Settings") now scrolls with the page, as in the original. Content scrolls up to the title bar.
- Back button: 2 px lower. Title: 1 px to the left.
- Section headers:
  - first header: top margin 15;
  - later headers: top margin 24, bottom margin 9;
  - no 1 px left indent.
- Card text: one-line titles 1 px higher; two-line cards have the title 2 px and the description 1 px higher.
- Descriptions and folder paths use the secondary text brush at 78 % opacity, which is the original's grey (170 on a card against our 207). The Change link starts 2 px closer to the path.
- The expander's content area no longer takes the header's MinHeight. The folder row is now 62 px tall, as in the original, where it was 63. Its text and the Open folder button are aligned with the original.
- Rows with an icon (microphone, system audio) are 1 px higher.
- About block:
  - 32 px between lines;
  - 44 px between links;
  - 57 px from the last link to Send feedback;
  - 32 px bottom margin, so the end of the page lines up.

**Home window**
- The body under the command bar is a layer (LayerFillColorDefault, 39) with a 1 px divider on top (DividerStrokeColorDefault, 49 at y 79), as in the original. The command bar's own bottom line now shows only over the editor and the player.
- Snip/record switch: two bordered segments, 39 and 38 px wide and 32 tall, the second overlapping the first by its border.
  - The selected segment has the raised fill, the stronger border and the accent bar 1 px above its bottom edge.
  - The other segment has the sunken fill.
  - Icons are 7 px from the top.
  - The selected segment draws over the other.
- New button: 76 px wide, content 1 px higher, and the plus uses the accent fill colour (76,194,255), not the accent text colour.
- Mode and delay buttons: 43 px wide, 5 px between icon and chevron, and the chevron is 10 px.
  - The mode dropdown stays enabled in record mode, as in the original. Only the delay is disabled there.
  - Disabled buttons keep a transparent background.
  - The "no delay" slash takes the disabled colour while the button is off.
- Separator: 24 px tall. Text extractor button: 2 px to the left.
- More button: E712 at 20 px, as the original's dots are 16 px wide.
- Landing hint:
  - 15 px higher;
  - the Windows key logo is 10.5 px with 0.5 px gaps, like the original's.
  - **Bug fix:** the hint never changed after the first switch between snip and record. It looked for its own placeholder, which the first update had removed.

## Glyphs (Segoe Fluent Icons, nearest match)

| Place | Original | Ours |
|---|---|---|
| Delay button | stopwatch with a slash | E916 (Stopwatch) with a drawn 1 px slash; was E823 (clock) |
| Text extractor | brackets with three left-aligned lines | F1A2 with EA37 at 8 px inside; was F1A2 with E8E4. The editor's Scan text button still uses F1A2 with E8E4 (editor.md); it could follow. |
| More | three dots, 16 px wide | E712 at 20 px |
| Mode, chevrons, snip/record, back, settings rows | the same code points as the original | unchanged (E722, E714, F407, E70D, E72B, E720, E7F3) |

The nearest glyphs were found by rendering every code point from E700 to F8FF of the system Segoe Fluent Icons font and fitting each against the reference crop. Nothing of the original's was copied.

## Known differences

1. **Window border.** The original's captures include the 1 px DWM window border. PrintWindow on our window does not. This accounts for about 0.27 percentage points of every screen.
2. **Title bar.** The app name and icon are ours, and that region is ignored. A few caption pixels differ (the original's border shows around x 250 and 460 on the top row).
3. **Mica.** The hidden desktop has no wallpaper for Mica to tint. The original's lower area carries a faint wallpaper tint (41,39,37 against our 39). This stays within the tolerance.
4. **Scroll indicator.** In p1, p2 and p3 the original shows its thin scroll indicator at the right edge, because the pointer was over the page when it was captured. Ours has no pointer on the hidden desktop.
5. **Content of our own** (most of p1 below the system audio card, and p2/p3):
   - the Recording quality expander;
   - the "Open gravesnip with Windows + Shift + S" default-handler card;
   - the Startup and updates section (start at sign-in, update check);
   - the About block's text and links (gravesnip, MIT, Source code, License). The original has its version, a copyright line and four Microsoft links.
   - "Snipping Tool" in the Print screen card reads "gravesnip".
   Because of these cards our page is longer, so p2 and p3 line up only at the end of the page.
6. **Text antialiasing.** The settings title and back arrow differ by sub-pixel weight only: their positions match, with an error of 5 to 7 grey levels. The landing hint's second half is 1 px to the left, from text width rounding.
7. **No reference capture** for home in snip mode, home and settings in the light theme, or the editor view (which shares the home command bar). These were checked by eye only, on hidden-desktop captures:
   - the selected segment and its borders;
   - the light fills;
   - the light-theme descriptions and paths, which stay readable with the 78 % opacity;
   - in the editor view, the command bar's bottom line and the editor's own bars, which are in place.
