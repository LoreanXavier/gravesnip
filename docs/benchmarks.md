# Benchmarks

Measured on 2026-12-10, 22:06 to 22:27, on the visible desktop with nobody using the PC.

- Ryzen 7 7800X3D, RTX 3090, one 2560x1440 monitor at 100% scale, Windows 11 26200
- Snipping Tool 11.2610.23.0 (package family `Microsoft.ScreenSketch_8wekyb3d8bbwe`)
- gravesnip 1.0.0, release build, running in the background as the `ms-screenclip` handler

Raw samples are in [`tests/results/2026-12-10/`](../tests/results/2026-12-10/). The chart in the README is drawn from
[`benchmarks.json`](benchmarks.json) by `python -I tools/bench_chart.py`.

## Method

- **Start.** Both apps are started with `Windows.System.Launcher.LaunchUriAsync("ms-screenclip:///?source=HotKey")`,
  the URI Windows sends for Win+Shift+S. Snipping Tool is targeted by its package family name, gravesnip is reached as
  the default handler, so its time includes the short-lived forwarder process. The stopwatch starts just before the
  call, in the same driver process for both.
- **Overlay shown.** A visible, uncloaked window covering the whole screen that belongs to the app's exe. Every hit
  was `gravesnip.overlay` for gravesnip and a `XamlWindow` of `SnippingTool.exe` for the original. This is when the
  window is shown, not when its first frame is on screen. gravesnip paints synchronously before showing; the
  original's XAML render delay after showing is not included, so if anything this favours the original.
- **Clipboard.** The same 600x400 drag in both apps. Timed from the synthetic mouse-up until the clipboard sequence
  number changes and an image format is present. A second figure reads the image bits back (CF_DIB), which forces any
  delayed rendering. Every sample was checked to be 600x400 in CF_DIB, CF_DIBV5 and PNG for both apps.
- **Quick markup.** Both apps were set to copy on mouse-up (quick markup off) for the clipboard runs. Snipping Tool's
  setting was turned back on afterwards.
- **Order.** The apps were interleaved in blocks of 5 so drift hits both. The first activation after at least 60 s of
  idle is a cold sample and is reported separately.
- **Timer.** 1 ms system timer and spinning polls, no `Sleep(1)` quantisation.

## Results

All times in ms. Median / p90 / min / max (n).

| Metric | gravesnip | Snipping Tool | Ratio of medians |
|---|---|---|---|
| Mouse-up to image announced on the clipboard | 1.87 / 2.34 / 1.42 / 2.93 (30) | 69.81 / 86.97 / 55.12 / 119.08 (30) | 37x |
| Mouse-up to image bits read back | 2.83 / 3.56 / 2.28 / 8.19 (30) | 80.34 / 98.44 / 62.76 / 129.06 (30) | 28x |
| Shortcut to overlay, app already running (after an Esc) | 80.25 / 185.85 / 69.48 / 263.96 (10) | 180.97 / 218.45 / 166.72 / 238.79 (9) | 2.3x |
| Shortcut to overlay, right after a completed snip | 92.89 / 191.31 / 75.36 / 245.80 (30) | 402.07 / 501.02 / 305.21 / 1703.01 (30) | 4.3x |
| Shortcut to overlay, cold (raw values) | 137.1, 115.5, 131.6 | 672.6, 446.2, 611.0 | |
| Real Win+Shift+S to overlay (gravesnip only) | 77.79 / 186.77 / 68.64 / 268.93 (10) | not run | |
| 4K frame to clipboard, in process, synthetic | 26.73 / 31.09 / 21.46 / 34.84 (60) | no equivalent | |

Notes:

- Snipping Tool closes its process after a copied snip, so "right after a completed snip" is a new process start
  every time (30 samples, 30 process IDs). gravesnip stays resident. The "app already running" row compares a
  reused process on both sides and is the fairer overlay figure.
- In the "already running" row, the original's first sample (485.9 ms) started a new process and is left out; with it
  the median is 184.06 ms. gravesnip's 10 samples all used the resident process.
- gravesnip's overlay times are bimodal: 24 of 30 between 75 and 110 ms, 6 between 160 and 250 ms. Those 6 are over
  the 150 ms budget in `tests/bugs/clipboard-latency.ps1`.
- Per block, the ratios stay the same: overlay medians 83.7/348.2, 102.2/433.2 and 93.5/417.7 ms; clipboard medians
  1.55/61.5, 2.08/72.9 and 1.90/69.8 ms.
- Only 2 or 3 cold samples per app exist, so no cold median is given.
- The overlay figures with both apps in their default state (quick markup on) were not re-measured. An earlier run
  with an older harness gave 73.6 ms for gravesnip and 122.8 ms for Snipping Tool (median of 8); that harness polled
  with `Get-Process` and its numbers are not comparable with these.

## Repeated activation (stuck instances)

`tests/bugs/repeat-activation.ps1`: 100 activations in about 2 s, mixed with Esc, 3 runs per app. Afterwards the test
counts processes and leftover overlays and tries one more capture.

| Run | gravesnip | Snipping Tool |
|---|---|---|
| 1 | 1 process, no overlay left, next capture worked | 5 extra processes, no overlay left, next capture worked |
| 2 | same | 6 extra processes, one full-screen overlay left on screen; the next snip landed on it and nothing was copied |
| 3 | same | 4 extra processes, no overlay left, next capture worked; firing the 100 activations took 3.5 s instead of 2 s |

Snipping Tool keeps one process alive after a plain Esc, so one extra process is normal for it. The leftovers above
are more than that. In runs 1 and 3 one of them served the next capture and then exited, so not every leftover was
hung. The test only logged how many Esc presses were sent in total, so it cannot say how many reached the orphaned
overlay in run 2.

## Memory

gravesnip's resident process used 90 to 95 MB of private memory in four snapshots (idle, 60 s after 1 snip, 60 s
after 12 snips, after all tests). Its working set swung between 6 and 52 MB as Windows trimmed it.

There is no fair number for Snipping Tool: after a copied snip it leaves no process, and the only one running during
the test was an older idle process started hours earlier. Its memory is not a cost of these snips, so no comparison
is given.

## Reproducing

These scripts use the visible desktop and send real input. Run them from Windows PowerShell 5 (`powershell.exe`).

```powershell
powershell.exe -NoProfile -File tests\bugs\clipboard-latency.ps1 -Target ours -Runs 20
```

```powershell
powershell.exe -NoProfile -File tests\bugs\clipboard-latency.ps1 -Target original -Runs 20
```

```powershell
powershell.exe -NoProfile -File tests\bugs\repeat-activation.ps1 -Target original -Count 100
```

```powershell
powershell.exe -NoProfile -File tests\bugs\overlay-latency.ps1
```

For the clipboard numbers, turn quick markup off in both apps first (the toggle on the overlay toolbar). The 4K
figure comes from `gravesnip.exe --bench-clipboard`.
