# Feature matrix

- Implemented: y = the current code covers the row, n = not yet or only partly (the note says which part), external = needs a private Microsoft service or system-only AI; the row says what we do instead.
- Test: the test that proves the row, as area::name; names containing ::tests:: are gravesnip-core unit tests and bugs::* are the scripts in tests/bugs, everything else is planned.
- Passing: y only when that test exists today and passes on our build.

Summary: 217 rows, 60 implemented, 8 external, 27 passing (recounted from the table on branch feat/setup). Reference build: Snipping Tool 11.2610.23.0 (see docs/environment.md).

## Activation and shortcuts

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| AC-01 | Win+Shift+S opens the capture overlay | Windows shortcut, sent to the default screen clip handler | Windows launches the protocol with source HotKey and we open the snip overlay on a frozen screen. Works once the user has picked us in Default apps. | y | `shortcuts::win_shift_s_real_input` | n |
| AC-02 | PrtScn opens the capture overlay | Windows keyboard accessibility setting for the Print Screen key | With that Windows setting on, PrtScn arrives as the same protocol with source PrintScreen and opens the same overlay. | y | `shortcuts::printscreen_real_input` | n |
| AC-03 | Win+Shift+R starts a recording selection | Windows shortcut named in tooltips and on the landing page | Opens the overlay directly in record mode. How the shell routes this key to the app is still unknown. | n | `shortcuts::win_shift_r_record` | n |
| AC-04 | Win+Shift+T opens the text extractor | Windows shortcut named in the text extractor tooltip | Opens the overlay directly in text extractor mode. Routing to be confirmed at runtime. | n | `shortcuts::win_shift_t_text_extractor` | n |
| AC-05 | Plain launch opens the main window | Start menu entry and taskbar | Launching with no arguments shows the landing page of the main window. Ours dispatches to an empty editor stub, so no window appears yet. | n | `activation::start_menu_opens_home` | n |
| AC-06 | Command-line launch with a file | Command-line alias of the app | Typing the app name in Run or a shell launches it with arguments passed through, and a file path opens that file in the editor. Ours resolves the path against the caller's folder, then hits the editor stub. | n | `activation::cli_file_argument` | n |
| AC-07 | Taskbar jump list | Right-click menu of the taskbar icon | Offers a new screenshot right away or after a 3, 5 or 10 second delay. | n | `activation::jump_list_entries` | n |
| AC-08 | Single instance with argument forwarding | App start | A second launch passes its arguments to the running copy over a named pipe and exits, so only one process ever owns the UI. | y | `instance::second_launch_forwards` | n |
| AC-09 | Resident process kept warm | Background process after sign-in | After the first launch one process stays running with the capture device and overlay ready, so a shortcut does not pay process start cost. The original declares no startup task. | y | `activation::resident_warm_start` | n |
| AC-10 | Turn off the resident process | Ours, settings | A switch so the process exits after each capture instead of staying resident. The settings field exists but nothing reads it. | n | `activation::keep_resident_off` | n |

## Protocol API

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| PR-01 | Image capture request with one mode | Launch API for other apps | A capture/image request with exactly one of rectangle, freeform or window opens the overlay in that mode. A missing or doubled mode is a bad request. | y | `uri::tests::documented_positive_vectors` | y |
| PR-02 | enabledModes limits the toolbar | Launch API, overlay toolbar | Modes in the enabledModes list are added to the ones the user may switch to, and the toolbar shows only those. The snip/record switch appears only when both kinds are allowed. | y | `protocol::enabled_modes_toolbar` | n |
| PR-03 | Successful image capture answers the caller | Launch API response | After the snip the redirect URI is opened with code 200, the correlation id and a file access token for the saved PNG. | y | `protocol::capture_image_roundtrip` | n |
| PR-04 | Cancel answers 499 | Launch API response | Esc or the close button sends code 499 with the cancel reason to the caller. | y | `protocol::cancel_reports_499` | n |
| PR-05 | A newer request replaces an unanswered one | Launch API, our choice | If a second capture request arrives before the first is answered, the first caller gets 499 so it is not left waiting. What the original does here is still to check. | y | `protocol::superseded_request_cancelled` | n |
| PR-06 | Invalid requests answer 400 | Launch API response | Unknown paths, mode flags with values, unknown enabledModes entries and unsupported versions fail with code 400. The caller's redirect URI and correlation id are still recovered so it hears back. | y | `uri::tests::negative_vectors` | y |
| PR-07 | Redirect URI validation | Launch API | The callback needs a valid scheme and must not carry a fragment, control characters, surrounding spaces or a UNC path, nor point at the screen clip, editor, web or file schemes. Length limits and drive-letter paths still need comparing with the original. | y | `uri::tests::redirect_rules` | y |
| PR-08 | API versions | Launch API | Versions 1.0, 1.1 and 1.2 are accepted and 1.2 is assumed when none is sent. Any other version is a bad request. | y | `protocol::api_version_rules` | n |
| PR-09 | Response URI format and correlation id | Launch API response | Code, reason and correlation id are appended after any query the redirect URI already has, with the reason percent-encoded. A missing correlation id is replaced by a freshly generated one. | y | `uri::tests::response_vectors` | y |
| PR-10 | Discover returns capabilities | Launch API | A discover request needs a redirect URI and is answered with a JSON list of supported paths, parameters and versions, without any UI. | y | `uri::tests::discover_and_edit` | y |
| PR-11 | Video capture request | Launch API | A capture/video request opens the overlay in record mode and returns the finished MP4 to the caller. Ours parses it and hands the region to the recorder, whose UI is an empty stub, so the caller never gets an answer. | n | `protocol::capture_video_roundtrip` | n |
| PR-12 | auto-save flag on a request | Launch API | The flag asks for the capture to be saved as well as returned. Ours parses it and then ignores it. | n | `protocol::auto_save_flag` | n |
| PR-13 | Launch for results | Protocol activation that hands a value back to a packaged caller | A caller can launch the protocol for results and receive the image when the app closes; video and discover answer not implemented on this path. Needs package identity on our side. | n | `protocol::launch_for_results` | n |
| PR-14 | Shell launch forms | Protocol activation from Windows itself | Plain activations such as source=HotKey or source=PrintScreen open the snip overlay, optional mode and delay hints are honoured, and unknown keys are ignored. | y | `uri::tests::shell_forms_from_windows` | y |
| PR-15 | Names are case and order insensitive | Protocol activation | Parameter names and mode values match regardless of case and of the order they come in. | y | `uri::tests::case_and_order_insensitive` | y |
| PR-16 | Legacy short verbs | Protocol activation | Short forms jump straight to a mode: each snip mode, all snip or all record modes, rectangle recording, text extractor, quick markup, and a new snip with a short, medium or long delay. Ours only reads mode and delay hints from the query. | n | `protocol::legacy_verbs` | n |
| PR-17 | Editor protocol opens an image | Editor protocol, used by the toast and Windows components | The edit URI opens an image in the editor from a file path or a shared access token, with source and temporary flags. Ours parses file and token, then hits the editor stub. | n | `protocol::screensketch_edit_opens_editor` | n |
| PR-18 | Message for a malformed launch | Error message in the app | A broken protocol launch shows a short error instead of failing silently. Ours only answers callers that sent a redirect URI. | n | `protocol::malformed_uri_message` | n |

## Capture overlay

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| OV-01 | Frozen screen before the overlay | Capture overlay | Every monitor is captured before the overlay shows, so the user selects on a still image. | y | `overlay::frozen_frame_matches_screen` | n |
| OV-02 | Capture backends, border and cursor | Capture pipeline | Windows Graphics Capture first, then desktop duplication, then GDI, with the device created once. Screenshots carry no yellow capture border and no mouse pointer. | y | `capture::backend_fallback` | n |
| OV-03 | Dim outside the selection | Capture overlay | The frozen image is darkened everywhere except the current selection. The dim level is a first guess, to be tuned against the original. | y | `parity::overlay_dim_light_100` | n |
| OV-04 | Rectangle mode | Capture overlay | Drag in any direction and the snip is taken on release. Very small drags are ignored. | y | `overlay::rectangle_snip` | n |
| OV-05 | Window mode | Capture overlay | The window under the pointer is highlighted and a click snips it, skipping hidden, minimised, cloaked and tool windows. The original's exact filter rules are still to confirm. | y | `overlay::window_snip` | n |
| OV-06 | Full screen mode | Capture overlay | Snips the whole screen at once. Ours takes all monitors when the mode is picked; which monitor the original takes on a multi-monitor setup needs checking. | y | `overlay::fullscreen_snip` | n |
| OV-07 | Freeform mode | Capture overlay | Draw any shape; it gets a white outline and everything outside it is white in the result. | y | `overlay::freeform_snip` | n |
| OV-08 | Freeform outline kept in the PNG | Saved screenshot file | The freeform outline is written into the saved PNG as metadata and read back when the file is reopened. | n | `overlay::freeform_metadata_roundtrip` | n |
| OV-09 | Size readout | Small label beside the selection | Width x height in pixels follows the selection while it is drawn. | y | `overlay::size_readout` | n |
| OV-10 | Cursors | Capture overlay | Crosshair over the screen and resize or move cursors over selection handles. The original also ships its own hand and eyedropper cursors. | y | `overlay::cursor_shapes` | n |
| OV-11 | Selection handles | Capture overlay | Eight handles resize a selection after it is drawn. Ours draws them, but only a recording selection can be adjusted; a snip ends on release. | n | `overlay::handles_resize` | n |
| OV-12 | Toolbar position and look | Overlay toolbar, top centre of the primary monitor | A floating acrylic bar at the top centre that slides up and fades when the snip is taken. Ours has a bar in that spot; looks and animation are not matched yet. | n | `parity::overlay_toolbar_light_100` | n |
| OV-13 | Snip / record switch | Overlay toolbar, first control | A segmented switch with camera and video icons whose knob slides to the selected side. | y | `overlay::kind_switch` | n |
| OV-14 | Capture mode dropdown | Overlay toolbar, second control | A rectangle icon with a chevron opens Rectangle, Window, Full screen and Freeform. Ours shows four separate buttons instead. | n | `overlay::mode_dropdown` | n |
| OV-15 | Last snip mode remembered | Overlay toolbar | The mode used last is selected again when the overlay next opens. | y | `overlay::last_mode_restored` | n |
| OV-16 | Delay before capture | Main window delay menu and jump list | No delay, 3, 5 or 10 seconds before the screen is frozen, with a countdown. Ours waits when a launch asks for a delay, but has no picker and shows no countdown. | n | `overlay::delay_countdown` | n |
| OV-17 | Close button | Overlay toolbar, right end | Closes the overlay without capturing anything. | y | `overlay::close_button` | n |
| OV-18 | Esc cancels | Capture overlay | Esc closes the overlay with nothing captured and tells a waiting API caller that the user cancelled. | y | `overlay::esc_cancels` | n |
| OV-19 | Right-click cancels a drag | Capture overlay | A right click during a drag drops the selection in progress and keeps the overlay open. | y | `overlay::right_click_cancels_drag` | n |
| OV-20 | Several monitors | Capture overlay, one layer per monitor | Each monitor gets its own overlay, and a selection across monitors is stitched into one image. | y | `overlay::multi_monitor_stitch` | n |
| OV-21 | Per-monitor DPI | Capture overlay and process settings | Coordinates stay in physical pixels, toolbar and handles scale per monitor, and the process is per-monitor DPI aware with long path support like the original. Mixed DPI is untested on the reference machine. | y | `overlay::mixed_dpi` | n |
| OV-22 | HDR screenshots | Capture pipeline, HDR colour corrector setting | On HDR monitors the capture is tone-mapped to SDR when the setting is on. The setting has its own toggle on the settings page. | n | `capture::hdr_tone_map` | n |
| OV-23 | Capture flash and shutter sound | Capture overlay | A short white flash and outline (about 300 ms) and a camera shutter sound when the snip is taken. | n | `parity::capture_flash_frames` | n |
| OV-24 | Colour picker button | Overlay toolbar, after the first separator | An eyedropper button switches the overlay to the colour picker (TX-10). | n | `overlay::color_picker_button` | n |
| OV-25 | Text extractor button | Overlay toolbar, after the colour picker | Switches the overlay to the text extractor (TX-01). | n | `overlay::text_extractor_button` | n |
| OV-26 | More tools menu with pinning | Overlay toolbar | Extra modes can sit in a dropdown or be pinned to the bar, up to 10, with a badge on new ones. The reference build shows its extras pinned; whether the menu exists there is to confirm. | n | `overlay::more_tools_pinning` | n |
| OV-27 | Perfect Screenshot | Overlay toolbar toggle, or Ctrl held while selecting | Snaps the dragged selection to the edges of the content underneath and says when it cannot. Ours would use plain edge detection (AI part in TX-13); not seen on the reference toolbar. | n | `overlay::smart_crop_edges` | n |
| OV-28 | Scrolling screenshot | Capture mode list | Pick a window and press start; the tool scrolls it and stitches one tall image. Looks feature-gated; presence on the reference build to confirm. | n | `overlay::scrolling_capture` | n |
| OV-29 | Capture bar with a Capture button | Small floating bar on the overlay | A hint, an accent "Capture" button and close; while busy the button turns into Cancel. Where this bar appears is to confirm at runtime. | n | `overlay::capture_bar_states` | n |
| OV-30 | Watchdog keeps the screen usable | Ours, crash safety | If the UI thread stops answering while the overlay is up, the process restarts so the screen is never left dimmed. | y | `stability::watchdog_undims` | n |

## Mark up before capture

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| MK-01 | Mark up toggle | Overlay toolbar, accent toggle after the mode dropdown | Turns on mark up before capture; Ctrl+E does the same. A tip explains it on first use. | n | `markup::toggle_and_shortcut` | n |
| MK-02 | Selection stays editable | Capture overlay with the toggle on | Releasing the mouse does not capture: the selection keeps its eight handles and can still be moved and resized. | n | `markup::selection_stays_editable` | n |
| MK-03 | Floating action bar | Bar under the selection | A bar appears under the selection holding the capture, share, text and drawing actions. | n | `parity::markup_bar_light_100` | n |
| MK-04 | Capture button | Floating action bar, accent split button | "Capture" (Ctrl+Enter) puts the marked-up selection on the clipboard and closes the overlay; the original takes 66 ms. | n | `markup::capture_copies_and_closes` | n |
| MK-05 | Save to and Copy only | Capture split button menu | "Save to" (Ctrl+S) writes a file and "Copy only" (Ctrl+C) copies without the usual follow-up. | n | `markup::split_menu_save_copy` | n |
| MK-06 | Share | Floating action bar | Opens the Windows share sheet with the marked-up image. | n | `markup::share` | n |
| MK-07 | Text extract from the bar | Floating action bar | Runs text recognition on the selection (TX-01). | n | `markup::text_extract` | n |
| MK-08 | Pen, highlighter and eraser | Floating action bar | Draw on the selection with the pen (Ctrl+B) or highlighter (Ctrl+H) and erase strokes (Ctrl+E). | n | `markup::ink_tools` | n |
| MK-09 | Shapes | Floating action bar | Rectangle, oval, line, arrow and emoji on the selection, edited the same way as in the editor. | n | `markup::shapes` | n |
| MK-10 | Undo and redo | Floating action bar | Ctrl+Z and Ctrl+Y step through strokes and shapes. | n | `markup::undo_redo` | n |
| MK-11 | Delete all markup | Floating action bar, last button | Clears every stroke and shape on the selection. | n | `markup::delete_all` | n |
| MK-12 | Text and blur in the bar | Floating action bar, one of the two shipped UI variants | Text boxes (Ctrl+T) and blur (Ctrl+U) exist in one variant but were not on the reference bar. Presence to confirm. | n | `markup::text_and_blur` | n |
| MK-13 | Visual search and Copilot in the bar | Floating action bar, when available | Buttons that hand the image to Bing visual search or Copilot; not on the reference bar. Same honest handoffs as TX-12 and TX-14. | external | `markup::online_actions` | n |

## After capture (clipboard, toast, auto-save)

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| AF-01 | Clipboard at mouse-up | Right after the snip | The bitmap goes on the clipboard in the same step that ends the selection, before toast, save or editor work starts. | y | `bugs::clipboard_latency` | y |
| AF-02 | Clipboard formats and retries | Clipboard | CF_DIBV5 is written at once, CF_DIB and PNG are promised and produced only when a program asks, and all of them are rendered before exit. Opening a busy clipboard is retried for a short while. | y | `clipboard::formats_paste_and_exit` | n |
| AF-03 | Auto-save screenshots | Pictures, Screenshots folder | Each snip is saved as a PNG named "Screenshot" plus date and time (YYYY-MM-DD HHMMSS) in the Screenshots folder or a chosen one, with a number added on clashes. The original's folder and name pattern are to confirm. | y | `aftercapture::autosave_name_and_folder` | n |
| AF-04 | Toast after a snip | Windows notification | Shows a thumbnail and says the snip is on the clipboard, with a different second line when it was also saved. | y | `toast::shows_thumbnail` | n |
| AF-05 | Toast click opens the editor | Windows notification | Clicking the toast opens that capture in the editor. Ours routes the click, but the editor is a stub. | n | `toast::click_opens_editor` | n |
| AF-06 | Toast buttons | Windows notification | A "Markup and share" button, and an open-folder action after auto-save. Ours shows no buttons. | n | `toast::action_buttons` | n |
| AF-07 | First auto-save hint | Windows notification | The first auto-save toast adds that auto-save can be turned off in settings. | n | `toast::autosave_first_hint` | n |
| AF-08 | Auto-save failures | Toast and error messages | The toast says the file could not be saved but the image is on the clipboard. Causes get their own text: no permission, disk full (opens Storage settings), missing folder, offline or network path, and a generic case. | n | `aftercapture::autosave_errors` | n |

## Editor window

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| ED-01 | Editor window | Main window after a capture | The capture on a scrollable canvas with the command bar on top and Mica behind; large images show a progress ring while loading. | n | `parity::editor_light_100` | n |
| ED-02 | Open file | Editor overflow menu, Ctrl+O | Opens an existing image in the editor. | n | `editor::open_file` | n |
| ED-03 | Open with for image files | File Explorer, Open with | Listed for 29 image types, camera raw formats included, opening the file in the editor. Ours registers 5 types and the editor is a stub. | n | `editor::open_with_registration` | n |
| ED-04 | Share target | Windows share sheet | Appears as a target when image files are shared from another app. Needs package identity; a signed sparse package is the likely route. | n | `editor::share_target` | n |
| ED-05 | Save as | Editor command bar, Ctrl+S | Save dialog with PNG, JPG and GIF and the default name "Screenshot"; the last file type is remembered. | n | `editor::save_as_types` | n |
| ED-06 | Copy | Editor command bar, Ctrl+C or Ctrl+Insert | Copies the edited image to the clipboard. | n | `editor::copy` | n |
| ED-07 | Edits follow to the clipboard | Editor, when automatic copy is on | Every change is pushed to the clipboard as it is made. | n | `editor::auto_copy_changes` | n |
| ED-08 | Share | Editor command bar | Opens the Windows share sheet with the image. | n | `editor::share_sheet` | n |
| ED-09 | Print | Editor overflow menu, Ctrl+P | Opens the system print dialog for the image. | n | `editor::print` | n |
| ED-10 | Edit in Paint | Editor command bar, right side | Saves a temporary copy and opens it in Paint, with an error if Paint cannot start. | n | `editor::edit_in_paint` | n |
| ED-11 | Open screenshots folder | Editor overflow menu | Opens the auto-save folder, with an error and a settings link if it cannot. | n | `editor::open_screenshots_folder` | n |
| ED-12 | Unsaved changes prompt and discard | Dialog when closing an edited capture | "Save", "Don't save" and "Cancel", shown only when the ask-to-save setting is on; Esc discards the capture. | n | `editor::unsaved_prompt` | n |
| ED-13 | Zoom | Editor zoom menu and slider | Actual size (Ctrl+0), fit to window (Ctrl+1) and zoom in or out (Ctrl+plus, Ctrl+minus), plus a slider with limits and panning when zoomed in. | n | `editor::zoom` | n |
| ED-14 | Overflow menu | Editor command bar, More button | Holds zoom, ruler, visual search, open file, open folder, print and settings. | n | `parity::editor_overflow_menu` | n |
| ED-15 | Canvas context menu | Right-click on the image | Save, copy, share, then visual search. | n | `editor::canvas_context_menu` | n |
| ED-16 | Multiple windows | Editor, and its toggle on the settings page | When on, each new capture opens in its own window instead of replacing the current one. | n | `editor::multiple_windows` | n |
| ED-17 | Confirmations, banners and busy animations | Editor, overlay and player | Check-mark pop on save and copy, a copied overlay on the canvas, banners that slide in and out, and an animated border while text or AI work runs. Timings come from the original's styles. | n | `parity::confirmations_and_banners` | n |
| ED-18 | Isolated image decoding | Opening a file | Files are decoded in a separate low-trust process and the result is checked before use. Ours would decode in a child process. | n | `editor::sandboxed_decode` | n |
| ED-19 | Editor error messages | Editor | Short errors for failed copy, save, print or open, an unsupported file type, window creation, no windows in window mode, and a generic fallback. | n | `editor::error_messages` | n |

## Editor tools

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| ET-01 | Ballpoint pen | Editor ink toolbar, Ctrl+B | Pen with a 30-colour named palette and size choice. | n | `tools::ballpoint` | n |
| ET-02 | Highlighter | Editor ink toolbar, Ctrl+H | Translucent strokes that blend over the image like the original. | n | `tools::highlighter_blend` | n |
| ET-03 | Eraser | Editor ink toolbar, Ctrl+E | Stroke eraser plus erase all. | n | `tools::eraser` | n |
| ET-04 | Ink smoothing and pressure | Editor canvas | The same pointer input gives the same pixels as the original, including smoothing, pressure and point filtering. | n | `parity::ink_strokes` | n |
| ET-05 | Touch writing | Editor ink toolbar toggle | Lets a finger draw instead of pan. | n | `tools::touch_writing` | n |
| ET-06 | Ruler | Editor overflow menu, Ctrl+R | A ruler on the canvas to draw straight along. The plan also mentions a protractor; none was found in the reference build. | n | `tools::ruler` | n |
| ET-07 | Draw and hold, straight lines | Editor and markup canvas | Holding the pointer still at the end of a stroke turns it into a clean line, arrow, rectangle, circle or ellipse. Holding Shift keeps a stroke straight. | n | `tools::draw_and_hold` | n |
| ET-08 | Shapes | Editor shapes toolbar | Rectangle, oval, line and arrow. | n | `tools::shapes` | n |
| ET-09 | Shape fill and outline | Shapes toolbar colour dropdowns | Separate fill and outline colours with their own transparency, and outline thickness. | n | `tools::shape_fill_outline` | n |
| ET-10 | Shape editing | Shape selection frame and its right-click menu | Corner, edge and end handles plus a round rotate handle; arrows move 1 px, Shift+arrows resize, Alt+arrows rotate. The menu offers delete and rotate right, left or 180. | n | `tools::shape_edit` | n |
| ET-11 | Emoji stickers | Shapes toolbar, emoji flyout | 18 emoji that can be placed, moved, resized and rotated. | n | `tools::emoji_stickers` | n |
| ET-12 | Text boxes | Editor ink toolbar, text tool | Font, size, bold, italic, underline, alignment, text and highlight colour; keyboard move 1 px, resize 10 px, rotate 15 degrees. Below 650 px the formatting buttons fold into one dropdown, and the right-click menu has cut, copy, paste and delete. | n | `tools::text_box` | n |
| ET-13 | Blur | Editor toolbar, Ctrl+U | Blur a region with an intensity slider; regions can be moved, resized and deleted. Exists in one UI variant; presence to confirm. | n | `tools::blur_region` | n |
| ET-14 | Crop | Editor command bar, crop mode | Handle-driven crop with a minimum size; Enter applies, Esc cancels and the top bar swaps to confirm, ignore and zoom. Handles may snap to detected edges (inferred). | n | `tools::crop` | n |
| ET-15 | Rotate image | Editor | Rotate left, right or 180 degrees. The strings exist but may only apply to shapes; confirm at runtime. | n | `tools::rotate_image` | n |
| ET-16 | Undo and redo | Editor command bar, Ctrl+Z and Ctrl+Y | Undo and redo every edit. | n | `tools::undo_redo` | n |
| ET-17 | Tool settings remembered | Editor | Pen and highlighter colour and width, the last shape with its colours, and text formatting come back next session. | n | `tools::settings_persist` | n |
| ET-18 | Select tool | Editor, Ctrl+W | Switches to selecting existing shapes and text. Bound in code; confirm at runtime. | n | `tools::select_ctrl_w` | n |

## Text actions and AI

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| TX-01 | Text extractor | Overlay mode, Win+Shift+T | Drag a region, its text is recognised and can be copied, with options to auto-copy and remove line breaks. Ours would use the Windows OCR API. | n | `text::extractor_copy` | n |
| TX-02 | Text recognition errors | Text extractor and editor | Messages for an image that is too large or too small, no text found, the scan limit reached and a failed copy. | n | `text::ocr_errors` | n |
| TX-03 | Text actions in the editor | Editor command bar, text actions | Recognised text becomes selectable over the image; copy a selection or all of it, with a menu for copy, select all (Ctrl+A) and redact (Ctrl+R). | n | `text::editor_select_copy` | n |
| TX-04 | Copy as table | Editor text actions | Detected tables are copied with their rows and columns kept. | n | `text::copy_as_table` | n |
| TX-05 | Quick redact | Editor text actions, redaction menu | Blacks out all email addresses and/or phone numbers and reports how many, with a reminder to check the result. | n | `text::quick_redact` | n |
| TX-06 | Manual redact | Editor text actions | Selected words can be redacted, single redactions undone and all of them removed. | n | `text::manual_redact` | n |
| TX-07 | On-device AI text recognition | Editor and text extractor | The original prefers Windows' on-device AI models, which need package identity and a restricted capability. We use the Windows OCR API instead. | external | `text::ai_ocr_fallback` | n |
| TX-08 | QR code actions | Editor, buttons over detected codes | Detected codes become accent buttons: open or copy a link, email or copy an address, call or copy a number, copy plain text. | n | `text::qr_actions` | n |
| TX-09 | QR detection errors | Editor | Says when no code was found or a copy failed. | n | `text::qr_no_result` | n |
| TX-10 | Colour picker | Overlay mode | A magnified loupe follows the pointer and a click copies the colour as HEX, RGB or HSL, then confirms it. The format choice is kept as the default. | n | `color::pick_and_copy` | n |
| TX-11 | Colour picker errors | Overlay | Retry-later messages when picking, zooming or copying a colour fails. | n | `color::errors` | n |
| TX-12 | Visual search with Bing | Editor overflow and canvas menu | The original uploads the image to Bing and opens the answer. Nearest honest handoff: open Bing visual search in the browser with the image on the clipboard. | external | `online::bing_visual_search` | n |
| TX-13 | AI object selection | Perfect Screenshot and image cutouts | A segmentation model finds the object under a point or box. It needs on-device models, so the nearest is edge-based snapping (OV-27). | external | `ai::object_selection` | n |
| TX-14 | Ask Copilot | Toolbar button, when available | Hands the capture to Copilot. Nearest: open the Copilot app with the image on the clipboard if it is installed, otherwise hide the button. | external | `online::copilot_handoff` | n |
| TX-15 | Click to Do | Main window and overlay, when available | Hands the screen to the Windows Click to Do feature (Win+Click, Win+Q). Nearest: start Click to Do if the system offers it, otherwise hide the button. | external | `ai::click_to_do_handoff` | n |
| TX-16 | Recall | Mode button, when available | A button that opens Recall. Nearest: launch Recall if the system has it, otherwise hide the button. | external | `ai::recall_handoff` | n |

## Recording

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| RC-01 | Record region selection | Capture overlay in record mode | Draw a region that stays adjustable until Start, with a first-run hint to draw it; the record mode is remembered apart from the snip mode. Ours ends the overlay on release and hands off to an empty recorder UI. | n | `record::region_select` | n |
| RC-02 | Window recording | Record mode list | Records a single window. | n | `record::window_mode` | n |
| RC-03 | Recording toolbar | Floating bar at the top | Before recording: accent Start, enabled once ready. During: pause, red stop, a timer, mic and system audio toggles, then cancel or discard. | n | `parity::record_bar_states` | n |
| RC-04 | Countdown | Before recording starts | A short countdown in its own window before frames are recorded. | n | `record::countdown` | n |
| RC-05 | Pause and resume | Recording toolbar | Pause stops the clock so video and audio have no gap, and the timer dims while paused. Our engine supports it; no UI yet. | n | `record::pause_resume` | n |
| RC-06 | Stop and open the result | Recording toolbar, red stop | Ends the recording, saves it and opens it in the player. | n | `record::stop_opens_player` | n |
| RC-07 | Cancel and discard | Recording toolbar, Esc | Cancel before the recorder is ready, discard once it runs; nothing is saved. | n | `record::cancel_discard` | n |
| RC-08 | Recorded area border | Around the recorded region | A border window marks the area being recorded. | n | `record::area_border` | n |
| RC-09 | Microphone toggle and device menu | Recording toolbar | A mute toggle, and with several microphones a wider button with a device list. When access is denied the button is disabled and a tip links to privacy settings. Ours has the toggle and, with several mics, the 56 DIP dropdown (Mute, separator, devices) on the overlay's record bar and on the control bar during a recording. It has mouse and keyboard access, remembers the choice in `recording.mic_device`, falls back to the default for an unplugged device, follows mics being plugged in and unplugged, and switches device live with no gap beyond the new device's open time. The denied-access state and tip are not done yet (docs/decisions/recording.md). | n | `tests/overlay/mic-picker.ps1`, `tests/overlay/bar-mic-menu.ps1`, `record_audio::mic_switch_mid_recording` | y |
| RC-10 | System audio toggle | Recording toolbar | Turns sound from the computer on or off for the recording. | n | `record::system_audio_toggle` | n |
| RC-11 | Recording engine | Recording pipeline | Captures the monitor, crops and scales on the GPU, encodes MP4 in hardware and mixes mic and system audio on one clock, tone-mapping HDR. Ours exists for SDR. The mic records the chosen device. It takes mono or stereo, 16 to 48 kHz, 16-bit, 24-bit or float input, and falls back to the mix format when 48 kHz float is refused. A mic that fails to start is logged and the recording goes on (docs/decisions/recording.md). HDR tone mapping is not done. | n | `record_audio::mic_sine_*`, `record_audio::mic_failure_keeps_recording` | y |
| RC-12 | Pre-start and in-flight checks | Recording pipeline | Checks free disk space, the graphics device and media support before starting, and stops cleanly on a lost display or frame backlog. | n | `record::prestart_checks` | n |
| RC-13 | Auto-save recordings | Videos, Screen Recordings folder | Each recording is saved as an MP4 named by date and time in Screen Recordings or a chosen folder, with its own toggle and Change button. | n | `record::autosave_name_and_folder` | n |
| RC-14 | Recording saved notice | Notification and player | Says recordings go to the Screen Recordings folder, with an open-folder button. Our toast strings exist; nothing shows them. | n | `record::saved_notice` | n |
| RC-15 | Recording errors | Error dialogs | Each failure has its own text and action: saved without sound, output device missing, exclusive audio conflict, Bluetooth mic lost, display lost, folder unwritable, time limit, media features missing, disk full, unknown, no mic permission. | n | `record::error_cases` | n |

## Video player and export

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| VP-01 | Player page | Main window after a recording | Play and pause (Space) and a seek bar in custom transport controls; Ctrl+N starts a new capture. | n | `player::play_pause_seek` | n |
| VP-02 | Volume and mute | Player volume flyout | A mute button and a 0 to 100 slider; M mutes. | n | `player::volume_mute` | n |
| VP-03 | Trim | Player, Ctrl+E | Start and end handles with fine skip steps; Enter applies, Esc cancels, and a trimmed video counts as unsaved. | n | `player::trim` | n |
| VP-04 | Save recording | Player command bar, Ctrl+S | Saves the MP4 to a chosen place. | n | `player::save` | n |
| VP-05 | Copy recording | Player command bar, Ctrl+C | Copies the video to the clipboard. | n | `player::copy` | n |
| VP-06 | Share recording | Player command bar | Opens the share sheet with the video. | n | `player::share` | n |
| VP-07 | Create GIF | Player, Ctrl+G | High (24 fps) or low (12 fps) quality with duration, size and estimated file size, then export or copy with progress and cancel. Errors show a short message with a Feedback Hub link. | n | `export::gif_dialog` | n |
| VP-08 | GIF length limit | Create GIF dialog | Clips longer than 30 s are cut to the first 30 s after a warning. | n | `export::gif_30s_limit` | n |
| VP-09 | GIF encoder | GIF export | Frames decoded from the MP4, scaled, given a palette and written with frame delays and a loop. Ours exists and runs only from a hidden test switch. | n | `export::gif_loop_and_fps` | n |
| VP-10 | Edit in Clipchamp | Player | Opens the video in Clipchamp, with an error if it cannot start. | n | `player::edit_in_clipchamp` | n |
| VP-11 | Open recordings folder | Player command bar | Opens the recordings folder, with an error if it is missing. | n | `player::open_recordings_folder` | n |

## Settings

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| ST-01 | Settings file | Ours: a JSON file in local app data | Missing fields take defaults, unknown ones are ignored, a broken file is kept aside and writes are atomic. Where the original stores its settings is still to find. | y | `settings::tests::round_trip_and_partial_files` | y |
| ST-02 | Settings page | Main window, settings page | Scrollable cards under Snipping, Screen recording, Shortcuts, Appearance and About, with Back (Alt+Left) to return. From 1200 px a side column holds the privacy links. | n | `parity::settings_page_dark_150` | n |
| ST-03 | Auto-copy can be turned off | Settings page, Snipping section | Separate toggles stop snips and recordings from going to the clipboard and from following later edits. Ours always copies a snip and never reads the setting. | n | `settings::auto_copy_toggles` | n |
| ST-04 | Auto-save settings row | Settings page, Snipping section | A toggle with the current folder and a "Change" button. Ours honours the stored value but has no page yet. | n | `settings::autosave_screenshots_row` | n |
| ST-05 | Ask to save settings | Settings page, Snipping and Screen recording sections | Separate toggles decide whether closing an edited screenshot or recording asks to save. | n | `settings::ask_to_save_rows` | n |
| ST-06 | Text scan after capture | Settings page, Snipping section | When on, recognition runs in the background on every new capture so text actions are ready at once; the toggle only shows when the feature is on. | n | `text::prescan` | n |
| ST-07 | Border on captures | Settings page, Snipping section | When on, an outline of the chosen colour and thickness is drawn around every capture; the row has a colour dialog with OK and Cancel, a thickness slider and a preview. Ours stores the values but draws nothing. | n | `aftercapture::outline_applied` | n |
| ST-08 | Audio defaults | Settings page, Screen recording section | Two toggles set whether mic and system audio start on. | n | `record::audio_defaults` | n |
| ST-09 | Print Screen key row | Settings page, Shortcuts section | Shows whether PrtScn opens the tool and links to the Windows keyboard accessibility page. | n | `settings::printscreen_row` | n |
| ST-10 | Default handler status | Settings page, Shortcuts section | Shows whether we are the default for Win+Shift+S; "Set as default" opens Windows' dialog and the row says "Not set yet" if it did not take. | y | `registration::tests::default_is_judged_against_the_registered_copy` | y |
| ST-11 | App theme | Settings page, Appearance | Light, Dark or Use system, applied on the next start. Ours stores the choice; no window uses it yet. | n | `settings::theme_choice` | n |
| ST-12 | About section | Settings page, About | Version, copyright, legal links, a third-party notices dialog and a feedback button. | n | `settings::about_section` | n |
| ST-13 | Import the original's settings | Ours, first run | Reads what it can from the original's settings and uses it as our starting values. | n | `settings::first_run_import` | n |

## Main window and navigation

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| MW-01 | Landing page | Main window, empty state | Headline, illustration and a shortcut tip that cross-fades between Win+Shift+S and Win+Shift+R. | n | `parity::landing_light_100` | n |
| MW-02 | Main top bar | Main window, top bar | New (Ctrl+N), snip/record switch, mode, delay, text extractor and Click to Do on the left, settings on the right. | n | `parity::main_bar_light_100` | n |
| MW-03 | New capture from the window | Main window, New | Hides the window, opens the overlay with the chosen mode and delay, and brings the result back into the editor. | n | `main::new_capture_roundtrip` | n |
| MW-04 | Settings navigation | Main window, settings button | Opens the settings page; Back returns to where the user was. | n | `main::settings_navigation` | n |
| MW-05 | What's new | Dialog on first run and after updates | A paged dialog of feature cards with light and dark artwork. | n | `main::whats_new_dialog` | n |
| MW-06 | Teaching tips | Overlay, editor and recording bar | First-use tips with a "Got it" button, for quick markup, quick redact and denied mic access. | n | `main::teaching_tips` | n |
| MW-07 | Window size | Main window | Default and minimum size per state, still to measure at runtime. | n | `main::window_sizes` | n |
| MW-08 | Responsive layouts | Editor, text toolbar, redaction toolbar and player | At set widths toolbars move to a second row, labels collapse to icons and bars narrow, as in the original. | n | `parity::responsive_widths` | n |
| MW-09 | Fluent styling, theme and Mica | All windows | Combo boxes, command bars, sliders, dialogs, banners and media controls use the stock Fluent styles and timings, follow the theme setting and sit on Mica. | n | `parity::controls_all_states` | n |
| MW-10 | Languages | All UI text | Text follows the Windows language, with en-US and tr-TR typed by hand. Ours has toast strings only. | n | `strings::en_tr_complete` | n |

## Accessibility and keyboard

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| AX-01 | Keyboard selection on the overlay | Capture overlay | Enter starts a selection and the arrow keys move or resize it, with a minimum size. | n | `a11y::overlay_keyboard_select` | n |
| AX-02 | Narrator announcements | Overlay and editor | Selection size, mode and kind changes are read out on the overlay, and tool, colour, zoom level and object move, resize or rotate in the editor. | n | `a11y::announcements` | n |
| AX-03 | Accessible names and positions | All windows | Every control's accessible name, role and position in set match the original, also when some buttons are hidden; access keys are cleared while a toolbar is open so they do not clash. | n | `parity::uia_tree` | n |
| AX-04 | Full shortcut table | Editor, overlay, player and settings | Every key binding the original declares works the same in ours; individual rows name the keys, this row is the whole-table diff. | n | `a11y::accelerator_table` | n |
| AX-05 | Formatting keys inside text boxes | Text box with focus | Ctrl+B, Ctrl+I and Ctrl+U format text while a text box has focus instead of switching tools. | n | `a11y::textbox_format_keys` | n |
| AX-06 | High contrast | All windows | High contrast themes use the system colours as the original does. | n | `parity::high_contrast` | n |

## Policies and enterprise

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| PO-01 | App turned off by policy | Group Policy | An administrator policy can turn the whole tool off. The value names are still to find. | n | `policy::app_disabled` | n |
| PO-02 | Recording turned off by policy | Group Policy, overlay and settings | When recording is not allowed the snip/record switch and record modes are greyed out. | n | `policy::recording_disabled` | n |
| PO-03 | Settings locked by policy | Settings page | Rows managed by policy show as disabled. | n | `policy::settings_locked` | n |
| PO-04 | Capture blocked | Notification | When protected content or a policy blocks capture, a toast says so instead of saving a black image. | n | `policy::capture_blocked_toast` | n |

## Installation, updates and coexistence

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| IN-01 | Handler registration without admin | Default apps, screen clip and editor protocols | Per-user keys make us a handler for both protocols, list us in Default apps and give our notifications their own name and icon. | y | `install::register_keys` | n |
| IN-02 | First-run handler prompt | Ours, first run and setup finish | One window at the end of setup and on first run: "Make Win+Shift+S open gravesnip" opens Windows' own "Select a default app for MS-SCREENCLIP links" dialog, then re-checks and says done, or "not set yet" with retry and the Default apps page. We never write the protected user choice. The dialog call itself is not run in tests (docs/decisions/setup.md). | y | `ui::handler::tests::every_state_has_a_way_out_and_the_right_first_button`, `tests/setup/render.ps1` | y |
| IN-03 | Default handler check | Ours | Reports whether we are the current default for the screen clip protocol. | y | `install::default_handler_query` | n |
| IN-04 | Start at login | Ours, sign-in | A Run entry starts the resident process in the background at sign-in, on by default. It always names the registered copy, never a dev or portable copy that happens to run. Uninstall removes it. | y | `registration::tests::run_entry_names_the_registered_copy` | y |
| IN-05 | Clean uninstall | Ours | `--uninstall` stops the running copy and removes every key, the Start menu entry, the Uninstall entry and the program folder; settings stay unless `--purge`. Windows then falls back to another handler; that fallback is not verified on the real default (see docs/decisions/packaging.md). | y | `install::tests::install_then_uninstall_keeps_settings` | y |
| IN-06 | Coexistence with the original | Installed Snipping Tool | We never touch the original package, and our handler choice should survive its re-registration or a store update. Untested. | y | `coexist::survives_original_reregister` | n |
| IN-07 | Installer and Start entry | Ours | `gravesnip.exe --install` (or the release's `-setup.exe` run without arguments) installs per user without admin rights into %LOCALAPPDATA%\Programs\gravesnip, with a Start menu entry, our own icon and an Installed apps entry; a portable zip keeps its data next to the exe. | y | `tests/install.rs::install_then_self_uninstall_in_temp_root` | y |
| IN-08 | Releases and winget | Ours | Builds published as GitHub Releases by Actions (ci.yml, release.yml), plus a winget manifest in packaging/winget. The workflows have not run yet. | y | `release::artifacts` | n |
| IN-09 | No telemetry | Ours | No network traffic except the update check; timing numbers stay in a local file. | y | `privacy::no_network` | n |
| IN-10 | Update over a running copy | Ours, setup | Setup waits for the resident process to exit, swaps the changed files with rollback on any failure, keeps the registry line for line, and restarts the resident (also under --quiet). Recording or unsaved work makes it wait (exit 2 when quiet). | y | `tests/install.rs::update_over_a_running_resident_restarts_it_and_keeps_the_registry`, `install::tests::a_failed_update_puts_the_old_files_back`, `tests/setup/e2e.ps1` | y |
| IN-11 | Lost default notice | Ours, resident | When Win+Shift+S stops opening gravesnip, one notification with Fix and Don't ask again; once per loss. Toast delivery is not tested. | y | `handler::tests::one_prompt_per_loss_after_a_second_look` | y |
| IN-10 | Toast service for Windows components | Background service of the original | Only allow-listed Windows components can ask the original to show its toast, and it needs package identity. We show our own toast instead. | external | `coexist::toast_service` | n |

## Bug fixes

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| BG-01 | Repeated Win+Shift+S | Bug 1 in the plan | A trigger while the overlay is open restarts the selection on that overlay; 100 triggers in 2 s mixed with Esc leave one process, no stray windows and a working next capture. | y | `bugs::repeat_activation` | y |
| BG-02 | Screenshot reaches the clipboard too late | Bug 2 in the plan | Under 50 ms from mouse-up to a pasteable image: ours 21.4 ms median, while on the original the same test saw no image in time and failed. The 4K case is not measured, since the machine has one 1440p monitor. | y | `bugs::clipboard_latency` | y |
| BG-03 | Overlay start time | Bug 2 in the plan | Under 150 ms from the shortcut to a visible overlay: ours 73.6 ms median, the original 122.8 ms. | y | `bugs::clipboard_latency` | y |
| BG-04 | Recording quality | Bug 3 in the plan | Hardware encoding with configurable settings, checked by recording a moving pattern and reading resolution, fps, bitrate and dropped frames with ffprobe. The engine exists; the test script and the UI do not. | n | `bugs::recording_quality` | n |

## Additions

| ID | Feature | Where in the original | Behaviour | Implemented | Test | Passing |
|---|---|---|---|---|---|---|
| AD-01 | Screen recording settings group | Settings page, Screen recording section (ours) | A group built from the same controls and spacing as its neighbours, holding the rows below. | n | `parity::recording_group_spacing` | n |
| AD-02 | Resolution rule | Recording settings group, value handling | Native, 1440p, 1080p or 720p map to an output size that never upscales and keeps aspect ratio with even sizes. Logic only; the picker is AD-01 and the end-to-end check is BG-04. | y | `recording::tests::downscale_keeps_aspect` | y |
| AD-03 | Frame rate rule | Recording settings group, value handling | 30, 60 or up to the display refresh, capped at the refresh rate. Logic only, like AD-02. | y | `recording::tests::fps_limited_by_refresh_and_codec_fallback` | y |
| AD-04 | Codec rule | Recording settings group, value handling | H.264, HEVC or AV1 where the GPU has an encoder, falling back to H.264. Logic only, like AD-02. | y | `recording::tests::fps_limited_by_refresh_and_codec_fallback` | y |
| AD-05 | Quality and bitrate rule | Recording settings group, value handling | Standard, High or Maximum presets scale with size and frame rate, or a fixed bitrate is used, and audio bitrate is kept between 64 and 320 kbps. Logic only, like AD-02. | y | `recording::tests::custom_bitrate` | y |
| AD-06 | Cursor on or off | Recording settings group | Whether the mouse pointer is drawn in recordings. The engine honours it, but recording has no UI path yet. | n | `record::cursor_toggle` | n |
| AD-07 | Recording defaults | Recording settings group, value handling | Native resolution, 60 fps, High quality, H.264 and the pointer shown, and older settings files fill in missing fields. Logic only, like AD-02. | y | `recording::tests::settings_json_defaults_fill_missing_fields` | y |
| AD-08 | Custom global shortcut | Settings page, Shortcuts section (ours) | A key combination of the user's choice as an alternative to Win+Shift+S, through a system hotkey. Only the settings field exists. | n | `hotkey::custom_registers` | n |
| AD-09 | Diagnose switch | Command line | Prints version, Windows build, handler status, start at login, monitors with DPI and recent timings, to the console or a text file. | y | `diag::diagnose_output` | n |
| AD-10 | Update check | Settings page (ours) | Once a day, if the toggle is on, asks the GitHub releases API for the latest release and shows a notification that opens the release page when it is newer. | y | `update::tests::compare` | y |

## Gaps still to investigate at runtime

1. The full grammar of the screen clip protocol: value formats for the rectangle, enabled modes, clipping mode and version keys, which paths accept which keys, and exactly what a caller gets back, both through the redirect URI and through launch for results.
2. How the editor protocol is meant to be called and how its callback template is filled in.
3. Which command-line arguments the app accepts, and what the taskbar jump list entries pass.
4. The message formats of the original's two background services (toast and isolated image check), and which processes really call them.
5. How PrtScn, Win+Shift+S, Win+Shift+R and Win+Shift+T reach the app, whether anything starts or warms up at sign-in, and what two hotkey settings with no visible UI are for. Also whether Alt+PrtScn and Win+PrtScn, which older strings mention, still do anything.
6. What kind of system object the original uses to hand a second launch to the running copy.
7. The policy value names that turn off the app and the named policy that turns off recording.
8. What the Click to Do, visual search, Copilot and Recall buttons start and with which arguments, and what their no-preview variants switch on.
9. What the toast shows after a capture and after auto-save, which buttons it has, and what a click opens.
10. Where the original keeps its settings, and every key's name, type and default, so first-run import can work.
11. The meaning of several plain number values passed around inside the app: launch mode, allowed modes, auto-save status, recording error type, active tool and banner type and severity.
12. Auto-save in practice: the folders it writes to, the file names it picks and the order of the save steps.
13. Window sizes: default and minimum size of the main window per state, and where each overlay toolbar sits on each monitor.
14. Which of the two shipped UI variants runs for each screen, and which feature switches exist with their defaults, since they decide the presence of several rows (Perfect Screenshot, scrolling capture, blur, text in the markup bar, More tools, Click to Do).
15. The text, visibility and click behaviour of every button in every state, which the compiled layouts leave out; a UI Automation walk of each screen is the cheapest way.
16. Shortcuts bound in code: Ctrl+W for select, the two zoom keys whose key is not in the layouts, and whether Ctrl+B, Ctrl+I and Ctrl+U reach the text box when it has focus.
17. Which strings are really unused (at least 62 have no static reference); the what's-new and blur strings are expected to be built at runtime.
18. Visuals that only exist at runtime: the animated busy border, what the cutouts mask is for and when it appears, which page shows an image preview, and the menu items built in code.
19. Which version of the Fluent control styles is in use; everything points to the newer one.
20. Screenshot details: how the frozen frame is taken, how several monitors and mixed DPI are handled, how HDR is handled, which monitor full screen mode takes, and when the shutter sound and flash play.
21. The filter rules for window mode (cloaked, minimised, tool and owned popup windows) and how the window bounds are computed.
22. The clipboard formats written for an image, a recording, text and a colour, and how the original retries a busy clipboard.
23. Recording encoder details: codec and container profile, default bitrate and frame rate, the recording scale factor, maximum length, HDR tone mapping and the rule for falling back from hardware to software encoding. Inspecting an output MP4 would settle most of it.
24. GIF export details: frame rate, scaling, palette and dithering, loop setting and maximum length.
25. The delay values; 3, 5 and 10 seconds are inferred from strings and timer artwork, not confirmed.
26. Text recognition limits: the quota behind the scan limit, the too-large and too-small sizes, which engine each kind of request uses, and when the automatic scan runs.
27. Algorithms we have to write ourselves: line and shape recognition with its hold thresholds, edge detection and snapping, the scrolling capture stitcher, email and phone detection for quick redact, the blur kernel and strength scale, arrow and shape geometry, and polygon clipping.
28. When the freeform outline is written into a PNG and how it is read back.
29. What two bundled segmentation model files and two unused value lists in the vision component are for.
30. The tr-TR strings and other language packs are not installed on the reference machine; adding the language through the Store needs the user's consent, and until then nothing is translated from the original.
31. The 125, 150 and 400 percent asset packs are not installed; judging by the 100 percent pack they hold only tiles and logos.
32. About 49 theme resources come from Windows itself rather than from any package and have to be resolved at runtime.
33. Whether image rotation exists or the rotate commands only apply to shapes, and whether any protractor exists (the plan lists one, the reference build shows none).
34. Where the small capture bar with a Capture button and a hint is used.
35. What the original does when a second launch API request arrives before the first one is answered (our choice is in PR-05).
