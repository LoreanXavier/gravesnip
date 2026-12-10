<div align="center">

# gravesnip

<a href="https://www.patreon.com/loreanxavier"><img src="https://img.shields.io/badge/Support%20the%20port%20on%20Patreon-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Support the port on Patreon" height="48"></a>

<img src="docs/media/icon.svg" alt="gravesnip icon: a white pixel-art ghost headstone between two yellow selection corners on a teal tile" width="128" height="128">

<!-- TODO: record docs/demo.gif (Win+Shift+S, a snip, the editor, a short recording). It does not exist yet. -->
<img src="docs/demo.gif" alt="gravesnip demo" width="100%">

</div>

gravesnip is a screen capture and screen recording app for Windows 11, written from scratch in Rust. It is meant to
replace the Windows 11 Snipping Tool: rectangle, window, freeform and full screen snips, a markup editor, text
extraction and screen recording. It was written to fix three problems the original has (see
[What it fixes](#what-it-fixes)). Not everything is done yet; [docs/feature-matrix.md](docs/feature-matrix.md) lists
each feature of the original and whether gravesnip has it.

It is not affiliated with or endorsed by Microsoft. Snipping Tool is a trademark of Microsoft. This repository holds
no Microsoft code, icons, images, sounds, fonts or strings.

<p align="center">
  <img src="docs/benchmark.svg" alt="Measured mouse-up-to-clipboard time, shortcut-to-overlay time and size on disk of gravesnip and the installed Snipping Tool" width="880">
</p>

The chart only shows metrics measured for both apps with the same method. Data: [docs/benchmarks.json](docs/benchmarks.json),
generator: `python -I tools/bench_chart.py`.

## Win+Shift+S and Print Screen

Windows sends Win+Shift+S, and Print Screen when "Use the Print screen key to open screen capture" is on, to whichever
app handles the `ms-screenclip:` protocol. gravesnip registers itself as a handler for your user account, but Windows
does not let an app make itself the default. You choose it once:

- the first time gravesnip starts, it asks and opens the right Settings page, or
- go to Settings > Apps > Default apps > gravesnip and set `ms-screenclip` (and `ms-screensketch`) to gravesnip.

To go back to Snipping Tool, pick Snipping Tool for `ms-screenclip` on the same page. gravesnip never writes the
protected `UserChoice` registry key.

## Install

Download `gravesnip-<version>-x64-setup.exe` from the [Releases page](https://github.com/LoreanXavier/gravesnip/releases/latest)
and run it. It needs no admin rights. It copies itself to `%LOCALAPPDATA%\Programs\gravesnip`, registers the protocol
handler for your user, adds a Start menu entry and an entry under Settings > Apps > Installed apps, and then starts
gravesnip, which shows the first-run prompt described above.

For a silent install (no prompt, nothing started afterwards):

```
gravesnip-<version>-x64-setup.exe --install --quiet
```

To update, run the setup of the new version. It closes the running copy and replaces it. Settings stay.

gravesnip checks GitHub once a day for a newer release and shows a notification if there is one. That request
(`https://api.github.com/repos/LoreanXavier/gravesnip/releases/latest`) is the only network access the app makes, and it
sends nothing else. Turn it off with Settings > Startup and updates > Check for updates.

## Uninstall

Use Settings > Apps > Installed apps > gravesnip > Uninstall, or run:

```
"%LOCALAPPDATA%\Programs\gravesnip\gravesnip.exe" --uninstall
```

This removes the protocol handler registration, the Start menu entry, the start-at-sign-in entry, the Installed apps
entry and the program folder. Your settings in `%LOCALAPPDATA%\gravesnip` are kept; add `--purge` to delete them as well.

gravesnip cannot hand Win+Shift+S back by itself, for the same reason it cannot take it over. Once its handler is gone,
Windows uses another registered handler for `ms-screenclip`, normally Snipping Tool, or asks you which app to use the
next time you press Win+Shift+S. If it asks, pick Snipping Tool.

## Portable

`gravesnip-<version>-x64-portable.zip` holds `gravesnip.exe`, `resources.pri` and `portable.txt`. Unzip it anywhere and run
`gravesnip.exe`. While `portable.txt` is next to the exe, settings and other app data are kept in a `data` folder next to
it instead of `%LOCALAPPDATA%\gravesnip`.

The portable copy still registers itself as the `ms-screenclip` handler for your user when it starts, since that is
how Win+Shift+S reaches it. Before deleting the folder, run `gravesnip.exe --unregister` to remove that registration.

## Requirements

- Windows 11, x64.
- The Microsoft.UI.Xaml 2.8 framework package (WinUI 2.8). gravesnip loads it at run time and does not ship it. It is
  installed together with Microsoft Store apps that use it, Snipping Tool among them, so it is already there on most
  Windows 11 PCs. To check, run `Get-AppxPackage Microsoft.UI.Xaml.2.8` in PowerShell.

If the package is missing, Win+Shift+S and the capture overlay still work, but the main window, the editor and the
settings cannot open. Opening the main window or the settings then shows a message about the missing package. To install the package, run
`winget install Microsoft.UI.Xaml.2.8`, or get `Microsoft.UI.Xaml.2.8.x64.appx` from Microsoft's
[microsoft-ui-xaml v2.8.6 release](https://github.com/microsoft/microsoft-ui-xaml/releases/tag/v2.8.6) and open it.

## What it fixes

Measured on one PC with a single 2560x1440 monitor at 100% scale (Windows 11 25H2, Ryzen 7 7800X3D, RTX 3090),
against Snipping Tool 11.2610.23.0.

### Repeated Win+Shift+S

Pressing the shortcut again while the overlay is open restarts the selection on the same
overlay. The test fires the shortcut 100 times in about 2 seconds, mixed with Esc, and was run 3 times per app.
gravesnip ended with one process and no overlay left on screen every time, and the next capture worked.
Snipping Tool left 4 to 6 extra processes behind in all 3 runs. In one of them a full screen overlay stayed on
screen, and the next snip landed on it and copied nothing.

### Slow clipboard

The snip is put on the clipboard before anything else runs (saving, the notification, the
thumbnail).

| | gravesnip | Snipping Tool | |
|---|---|---|---|
| Mouse-up to image on the clipboard, 600x400 snip | 1.9 ms (median of 30) | 69.8 ms (median of 30) | 37x faster |
| Mouse-up until the image can be read back | 2.8 ms | 80.3 ms | 28x faster |
| Shortcut to overlay, app already running | 80.3 ms (median of 10) | 181.0 ms (median of 9) | 2.3x faster |
| Shortcut to overlay right after a snip | 92.9 ms (median of 30) | 402.1 ms (median of 30) | 4.3x faster |
| Mouse-up to clipboard, 4K frame (synthetic, 50 ms budget) | 26.7 ms median, 34.8 ms max (n=60) | no equivalent test | |

Snipping Tool closes its process after each copied snip, so the next shortcut starts a new process. That is why
the last overlay row is slower for it. Both apps had "quick markup" turned off for the clipboard and after-a-snip
rows, so mouse-up copies straight away in both. Method, all samples and caveats: [docs/benchmarks.md](docs/benchmarks.md).

### Recording quality

Resolution, frame rate, codec and bitrate can be set in Settings > Screen recording >
Recording quality. Encoding uses the GPU. H.264 and HEVC recordings at 60 fps had 0 dropped frames out of 300.

The test scripts are in `tests/bugs/`, and the raw results are in `tests/results/2026-12-10/`.

## Building from source

You need:

- Rust (the version is pinned by `rust-toolchain.toml`: stable, MSVC target),
- Visual Studio Build Tools with the Windows SDK (for `makepri.exe`), and
- the WinUI 2.8 metadata file `Microsoft.UI.Xaml.winmd`. The build takes it from the installed Microsoft.UI.Xaml.2.8
  package. On a machine without it, set `GRAVESNIP_MUX_WINMD` to the `lib\uap10.0\Microsoft.UI.Xaml.winmd` file from
  the [Microsoft.UI.Xaml 2.8 NuGet package](https://www.nuget.org/packages/Microsoft.UI.Xaml/).

```
cargo build --release
cargo test --workspace
pwsh scripts/package.ps1
```

`scripts/package.ps1` writes the setup exe, the portable zip, `SHA256SUMS` and filled-in winget manifests to `dist/`.

## License

MIT, see [LICENSE](LICENSE).
