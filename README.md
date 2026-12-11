<div align="center">

# gravesnip

<a href="https://www.patreon.com/loreanxavier"><img src="https://img.shields.io/badge/Support%20the%20port%20on%20Patreon-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Support the port on Patreon" height="48"></a>

<img src="docs/media/icon.svg" alt="gravesnip icon: a white pixel-art ghost headstone between two yellow selection corners on a teal tile" width="128" height="128">

<img src="docs/demo.gif" alt="gravesnip demo: Win+Shift+S opens the overlay, a drag snips the benchmark chart, the snip opens in the editor, then the mouse-up-to-clipboard race, 1.87 ms against 69.81 ms" width="100%">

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
app handles the `ms-screenclip:` protocol. gravesnip registers itself as a handler for your user account, but only
you can make it the default: Windows protects that choice, and gravesnip never writes it.

It takes one button and two clicks in Windows' dialog. At the end of setup (and the first time gravesnip starts) a
window offers **Make Win+Shift+S open gravesnip**. That opens Windows' own "Select a default app for MS-SCREENCLIP
links" dialog; select gravesnip, then **Set default**. The window then checks that Windows took the choice and says so,
or offers to try again. If gravesnip already is the default, the window says so and there is nothing to click.

The same button is in Settings > Shortcuts > Open gravesnip with Windows + Shift + S. If Windows' dialog cannot open,
gravesnip opens Settings > Apps > Default apps > gravesnip instead, where you set `MS-SCREENCLIP` to gravesnip.

If something later takes Win+Shift+S back (a Windows update, or another app), gravesnip shows one notification with
**Fix** and **Don't ask again** (or the same window, if notifications are turned off). It asks once per change, not again until it has been the default in between. Making
gravesnip the default again (from the window or from Settings) turns a "Don't ask again" back off.

Only `ms-screenclip` is set this way: it is what Win+Shift+S and Print Screen use. gravesnip also registers for
`ms-screensketch`, which only a few older entry points still open; set it under Settings > Apps > Default apps >
gravesnip if you want it too.

To go back to Snipping Tool, pick Snipping Tool in the same dialog, or for `MS-SCREENCLIP` under Settings > Apps >
Default apps.

## Install

Download `gravesnip-<version>-x64-setup.exe` from the [Releases page](https://github.com/LoreanXavier/gravesnip/releases/latest)
and run it. No admin rights are needed. From the download to a working Win+Shift+S:

1. Run the setup. Windows may show "Windows protected your PC" (SmartScreen), because the setup is not code-signed and
   is new. Choose **More info**, then **Run anyway**. Edge or Chrome may also ask you to keep the download first.
2. Setup copies gravesnip to `%LOCALAPPDATA%\Programs\gravesnip`, registers it for your user, adds a Start menu entry and
   an entry under Settings > Apps > Installed apps, starts gravesnip and shows its finish window.
3. Click **Make Win+Shift+S open gravesnip**, select gravesnip in Windows' dialog, then **Set default**.

With winget, once the package is published there: `winget install LoreanXavier.gravesnip` (then step 3, from the
window or from Settings).

For a silent install (no window, nothing started afterwards unless an update stopped a running copy):

```
gravesnip-<version>-x64-setup.exe --install --quiet
```

### Updates

Run the setup of the new version, or `winget upgrade LoreanXavier.gravesnip`. Setup closes the running copy, waits for
it to exit, replaces the files and starts it again; settings, the default choice and the registration stay as they
are (the same names, paths and commands), so Win+Shift+S keeps working without choosing again. If anything fails, the
previous version is put back and started. While gravesnip is recording or has an unsaved screenshot open, setup does
not close it: it asks you to finish first (silent setup exits with code 2). Setup refuses to install an older
version over a newer one unless `--force` is given.

gravesnip checks GitHub once a day for a newer release and shows a notification if there is one. That request
(`https://api.github.com/repos/LoreanXavier/gravesnip/releases/latest`) is the only network access the app makes, and it
sends nothing else. Turn it off with Settings > Startup and updates > Check for updates.

## Uninstall

Use Settings > Apps > Installed apps > gravesnip > Uninstall, or run:

```
"%LOCALAPPDATA%\Programs\gravesnip\gravesnip.exe" --uninstall
```

This closes gravesnip and removes the program folder, the protocol handler registration, the Start menu entry, the
start-at-sign-in entry and the Installed apps entry. If a file cannot be removed, nothing is unregistered and you are
told why. Your settings in `%LOCALAPPDATA%\gravesnip` are kept; add `--purge` to delete them as well.

gravesnip cannot hand Win+Shift+S back by itself, for the same reason it cannot take it over. Once its handler is gone,
Windows uses another registered handler for `ms-screenclip`, normally Snipping Tool, or asks you which app to use the
next time you press Win+Shift+S. If it asks, pick Snipping Tool.

## Portable

`gravesnip-<version>-x64-portable.zip` holds `gravesnip.exe`, `resources.pri` and `portable.txt`. Unzip it anywhere and run
`gravesnip.exe`. While `portable.txt` is next to the exe, settings and other app data are kept in a `data` folder next to
it instead of `%LOCALAPPDATA%\gravesnip`.

The portable copy still registers itself as the `ms-screenclip` handler for your user when it starts, since that is
how Win+Shift+S reaches it. Before deleting the folder, run `gravesnip.exe --unregister` to remove that registration.

If you later install gravesnip with the setup, the installed copy takes over the registration (including a handler
name an older build used, such as `snip-rs.screenclip`), so the default you chose keeps working and now opens the
installed copy. The portable folder itself is left alone.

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

## AI Disclosure

AI coding tools were used in developing and debugging this app. My focus has been on matching the original Snipping
Tool: comparing builds with it, finding what differs, testing on a real Windows 11 PC and deciding what to fix first.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Issues: [bug report](https://github.com/LoreanXavier/gravesnip/issues/new?template=bug_report.yml),
[missing feature](https://github.com/LoreanXavier/gravesnip/issues/new?template=missing_feature.yml).

## License

MIT, see [LICENSE](LICENSE).
