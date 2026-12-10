# Screen recording: decisions and open questions

Newest at the bottom of each section.

## Decisions

### 2026-12-10: the microphone records silence

Report: while recording, the microphone does not work, and the recording bar has no way to choose the microphone like the original has.

- **Root cause.** The mic source always opened the default capture endpoint (`GetDefaultAudioEndpoint(eCapture, eConsole)`). The bar had no device picker, so nothing else could be chosen. On the reference machine the default is a virtual webcam mic, "Microphone (Iriun Webcam)", and it delivers exact digital zeros while no phone is connected. The real headset, "Microphone (H2015 Pro)", is only the eCommunications default. No error was raised and nothing was logged. The user's 39.5 s recording opened the mic for its whole length (CapabilityAccessManager) and has no audio error in metrics.jsonl.
- **Evidence.** These are headless runs (`--test-record` with `SNIP_TEST_AUDIO=1`) that decode the MP4's audio track.

  | Build | Device | Peak | RMS |
  | --- | --- | --- | --- |
  | Before (4aab289), default device | Iriun | 0.0 | 0.0 |
  | After (5a43610), `recording.mic_device` = H2015 | H2015 Pro, "2ch 48000 Hz 32-bit float (autoconvert)" | 0.516 | 0.0795 (speech) |

  - The before run captured 141600 frames, all of them zero.
  - `real_mic_records_chosen_device` fails before the fix (it opens Iriun, peak 0) and passes after it.
  - A second virtual device, V-Z632, is also digital silence.
- **Endpoint id spelling.** The device ids we store are the exact strings from `EnumAudioEndpoints`, in lower case. `GetDevice` also accepts an upper-case GUID, for example one copied from a PnP InstanceId. With that spelling, though, `IAudioClient::Initialize` fails with 0x887C001A for every format and flag combination we tried. `resolve_mic` matches case-insensitively and returns the enumerated spelling.
- **Format chain.** The mic is opened in this order:
  1. 48 kHz stereo float with `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`.
  2. The device mix format, on a fresh client.

  There is no third step. An `IsFormatSupported` closest-match step was tried and removed: in shared mode its suggestion is the mix format (measured on the H2015 Pro: asked for 2ch 48 kHz float, it returned S_FALSE with 1ch 48 kHz float, the mix format), so it only retried what step 2 had just failed.

  Every failure is kept in the source's `attempts`. Mono, 44.1 kHz, 16-bit, 24-bit, 32-bit and float input is converted to stereo float and resampled to 48 kHz. `GRAVESNIP_TEST_NO_AUTOCONVERT` skips step 1. `real_mic_mix_format_fallback` covers it.
- **A failing mic does not stop the recording.**
  - The mic source ends on its own and the recording continues with video and the other audio.
  - A `recording_audio_source` event with state `fail` is logged, carrying the device, HRESULT, message and attempts. When a device starts, the event has state `start`, with the device and format.
  - `recording_saved` now carries per-source `started`, `frames`, `peak` and `mixed_frames`.
  - The control bar shows a failed mic as off.
- **Tail of the track.** Before, sources stopped on the engine's stop flag, which lost their last packet (about 58 ms of silence at the end). Now they run until the engine has finished with them. The final mix waits up to 150 ms for every live source to cover the end. Measured tail is 14.6 ms, the AAC padding.
- **Test hooks.**
  - `GRAVESNIP_TEST_MIC_SINE=<hz>[,<ch>x<rate>x<bits>[f]]` replaces the device with a sine. It goes through the same convert, resample, timeline and mixer path as WASAPI.
  - `GRAVESNIP_TEST_MICS=id=name;...` replaces the device list. The first entry is the default. `GRAVESNIP_TEST_MICS_FILE=<path>` holds the same in a file that is re-read, so a test can plug and unplug devices; its content stands in for the device-change notification.
  - `SNIP_TEST_SWITCH_MIC=<id>` switches the mic halfway through a headless run.

### 2026-12-10: microphone picker

- **The original.** This comes from the RecordingOverlayToolbar XAML in re/.
  - With one mic, the button is the 32x32 MicrophoneToggleButton.
  - With more than one, it is MultiMicrophoneToggleButton. Its spec: 56x32, CornerRadius 3, no fill or border at rest. Content is the mic glyph and ChevronDownSmall (E96E) at 8 px, with 8 px spacing.
  - The button opens a MenuFlyout: a ToggleMenuFlyoutItem "Mute" (checked while the mic is off), a separator, then device items that are added in code.
  - The mic buttons sit outside the pre-recording and recording control groups, so they are there in both states.
  - The settings key `SelectedMicrophoneId` shows the choice is remembered.
- **Ours.**
  - **Overlay recording bar.** This is the same 56 DIP button. It has no Style in the original, so the default Button states apply: ControlFillColorSecondary on hover, ControlFillColorTertiary with TextFillColorSecondary text when pressed (not our subtle-button brushes). The single-mic toggle keeps SubtleIconButtonStyle.
  - **Menu rows.** The separator is 3 DIP (WinUI 2.8: 1 px line, 1 px padding above and below). Mute is a ToggleMenuFlyoutItem: E73E at 12 px, text 24 px after the 11 px padding. Devices are RadioMenuFlyoutItems: the chosen one has RadioBullet E915 at 12 px in TextFillColorSecondary (primary on hover), text 28 px after the padding. The radio type is inferred: `SnippingToolUI.dll` names `RadioMenuFlyoutItem` among the toolbar's microphone strings and no XAML uses it, so the device rows added in code are the only place it can be. The accent pill we used before belongs to the app's `ListToggleMenuFlyoutItemStyle`, which only the text toolbar's toggle items use.
  - **Saving the choice.** It is saved as `recording.mic_device`, the endpoint id; None means the system default. `Outcome::RecordRegion` carries it, and `recorder::start` passes it to the engine as `SourceKind::Mic(id)`.
  - **Keyboard.** Tab focuses the button and Enter or Space opens the menu on the checked device. Up and Down skip the separator, Enter picks and Tab closes.
- **Picking a device turns the mic on.** The user asked for that mic, so the pick unmutes it. The original's code-behind is NativeAOT and could not be read, so this is our choice.
- **Unplugged device.** A remembered device that is not plugged in shows as the default, with the default checked, and the recording uses the default. The saved id is kept, so the device is used again when it comes back.
- **Device changes.** The original re-lists devices when the flyout opens and runs device watchers. Ours re-lists when the menu opens, and `recorder::mic_generation` (an `IMMNotificationClient` registered once, on its own MTA thread) tells the bars when devices were added, removed, enabled or disabled, or the default capture device changed. The overlay checks it on a 500 ms timer while the recording bar shows, the control bar on its 250 ms tick.
  - A list that changed closes an open mic menu, because its rows index the old list.
  - Going from one mic to two turns the toggle into the dropdown and back; the control bar is re-centred for its new width.
  - During a recording the bar re-resolves the device (the saved choice while present, else the default) and reopens it if it had failed. So an unplugged mic falls back to the default and comes back when it is plugged in again. A retry happens only on a device change, so a missing device does not fill the report with failed sources.
- **During a recording.** The control bar has the same button and menu. Because the bar never takes focus, the menu is a layered, non-activating window excluded from capture.
  - **Light dismiss.** Mouse capture would not see clicks on other apps, because a background window only gets mouse input over itself. So while the menu is open, a 50 ms timer watches the mouse buttons, and a press outside the menu and the bar closes it. Pressing the dropdown again also closes it. Posted messages cannot exercise the outside-click path, so it is unverified.
  - **Switching.** Picking a device closes the old device and opens the new one in the same recording (`Recording::set_mic_device`). The old source stops capturing but stays in the mix until the mixer, which runs `LAG_HNS` (150 ms) behind real time, has taken all it captured; drained sources then move to the report list.
    - Before, the old source left the mix at once and its last 150 ms of audio was lost at every switch: a 152.9 ms silent hole in a sine run, 64800 of 71999 captured frames mixed.
    - Now: 0 frames lost (71999 of 71999 in two 3 s runs, 5759999 of 5759999 in a 240 s run). The longest quiet stretch at the switch is 3 to 7.2 ms with the test sine. With real devices the new device's open time remains: about 31 ms in one H2015 Pro to V-Z632 run (frames not covered, minus the 22 ms start latency of a run without a switch).
  - **Late start.** A mic source that starts mid-recording (unmuted, switched or retried) begins its timeline at its first packet. Before, the timeline was padded with zeros from frame 0: in a review run, a switch 120 s in took peak private memory from 114 MB to 194 MB (it would be gigabytes 30 minutes in). Now a 240 s run with a switch at 120 s peaks at 117 MB, the same as without a switch. The first packet is also placed at its own time: before, one that arrived within 20 ms of the start was moved to frame 0. The quiet tail of the sine runs went from about 15 ms (14.6 ms reported earlier) to 5.4 ms, which fits the mic having been about 10 ms early; this is inferred from the tail, not measured against the video. The sine tests check the level with `peak_settled`, because the sine now starts as a step a few ms in and AAC rings at the step.
  - **Picks while starting.** The bar is clickable while the recording starts (encoder probing, first frame). Once it has started, the bar's mute state, device and system-audio toggle are applied to it, mute first, so a choice made meanwhile is the one recorded.
  - **Retry.** A mic that failed shows as off; turning it on (the toggle, or Mute in the menu, which then shows checked) or picking the same device again reopens it.
  - **Metrics.** `recording_saved` sums the mic sources and adds `mic_sources`.
  - **Tests.**
    - `mixed_frames` counts captured frames only. It used to count the zeros that fill gaps, so it could not see a hole. The decoded track's `longest_quiet_ms` (inside the settled span) now catches one.
    - `mic_switch_mid_recording` checks the engine: everything the old device captured is mixed, and the longest quiet stretch is under 30 ms. The `mic_sine_*` tests allow 5 ms.
    - `tests/overlay/bar-mic-menu.ps1` runs the real countdown and bar on the hidden desktop, with headless frames, a sine and a fake device list. It posts clicks on the dropdown and the 2nd device, then checks the open and closed menu, the saved choice, both sources in `recording_saved`, the decoded level and that there is no hole. Two more runs: a device picked while the recording starts (`SNIP_TEST_BAR_EARLY`), and a second mic plugged in mid-recording (`SNIP_TEST_BAR_PLUG` rewrites `GRAVESNIP_TEST_MICS_FILE`).
    - `tests/overlay/mic-picker.ps1` also plugs and unplugs a mic while the overlay's bar shows.
    - `mic_retry_same_device` picks a failed device again and checks that it is retried. `device_watch_registers` checks that the watcher registers. Its callbacks have not been seen firing here: the refresh tests use the file stand-in, and no device was plugged or unplugged.
- **The metrics write moved off the capture thread.** `mic_switch_mid_recording` failed about twice in 16 parallel runs. In the failing run the new source delivered only 110 ms of its 1.5 s. Our explanation, not measured inside the source thread: the start event's metrics write was slow (a virus scan of metrics.jsonl, perhaps), and it ran before the device started. The event is now written from its own thread. Since then the test has passed 20 times in a row in a loop and 8 times under `cargo test --workspace`.
- **Hidden-desktop input.** Hidden-desktop tests now ignore the real Shift and Ctrl keys. With `GRAVESNIP_TEST_FRAME` set, only posted keys count.
  - What we saw: the tests' Tab order sometimes ran backwards.
  - Our explanation, not verified: `GetKeyState` follows the visible desktop's keyboard, and Shift was held there.
- **No notification in tests.** Under `GRAVESNIP_TEST_QUIET`, the recording-saved toast is not shown.
- **Wording.**
  - The menu toggle uses the original's "Mute" string. Ours in Turkish is "Sesi kapat", the wording the player already uses for "Mute (M)". The original's tr-TR string could not be checked, because that language pack is not installed here.
  - The single-mic button keeps "Mute microphone" and "Unmute microphone" (tr-TR: "Mikrofonu kapat" and "Mikrofonu aç").
  - The original has no tooltip on the multi-mic button, so ours has none either.
  - The original has no "default device" string, so device names are shown as Windows reports them.

## Open questions

- **Device rows.** The original adds them in code that we could not read. The item type is inferred to be RadioMenuFlyoutItem (see above); how it orders them is unknown.
- **Default device.** It is unknown which default the original records from when nothing is chosen, eConsole or eCommunications. We use eConsole.
- **Picking while muted.** Whether the original unmutes, and whether the device menu is disabled during a recording, are unknown.
- **Colours.** The control bar's menu hover and pressed colours are approximations.
- **Control bar keyboard.** The control bar has no keyboard access, because it never takes focus. That is unchanged from before.
- **Access denied.** When microphone access is denied in Privacy settings, the original disables the button and shows a tip. That is not done yet (RC-09).
