# Packaging and release decisions

Branch feat/packaging, 2026-12-10. Newest at the bottom of each section.

## Installer

Updated by [setup.md](setup.md) (branch feat/setup): how the running copy is stopped, the swap with rollback, what starts after a quiet install, exit codes and the uninstall order changed there.

- **Built into the exe.** `gravesnip.exe --install [--quiet]` and `--uninstall [--quiet] [--purge]` live in `crates/gravesnip/src/install.rs`. No admin rights anywhere: files go to `%LOCALAPPDATA%\Programs\gravesnip`, registry writes go under HKCU only, and `UserChoice` is never written.
- **Setup trigger is the file name, not the location.** The release file `gravesnip-<ver>-x64-setup.exe` is the plain exe under another name. An exe whose name ends in `-setup` installs itself when started without arguments. Keying this on "started from outside the install folder" was rejected: every dev or test run from `target\` would then install into the real profile.
- **What it carries.** build.rs now also writes `resources.pri` into `OUT_DIR`, and the exe embeds it with `include_bytes!`, plus `res/app-256.png`. `--install` writes them as `resources.pri` and `app.png` (the toast icon `registration::register_at` looks for). If makepri is missing, the embedded pri is empty: install logs it and skips it, and `package.ps1` refuses to package.
- **Steps.** Stop a running resident (`--quit` over the pipe, then wait up to 5 s for the mutex), copy the exe (a locked exe is renamed to `gravesnip.exe.old<n>` first), write the resources, delete a stray `portable.txt`, `registration::register_at` with the installed path, the Run entry if `start_at_login` is on (default on), a Start menu shortcut via IShellLink, then the Uninstall entry: DisplayName, DisplayVersion, Publisher LoreanXavier, DisplayIcon, InstallLocation, UninstallString, QuietUninstallString, URLInfoAbout, NoModify, NoRepair, EstimatedSize (KB). A non-quiet install then starts the installed copy, which shows the first-run handler prompt. `--quiet` starts nothing and shows no dialogs, so winget's silent install leaves the user's screen alone. Progress and errors go to `install.log` in the data folder.
- **registration.rs** now takes the registry root and the exe path (`register_at`, `unregister_at`, `set_start_at_login_at`). The old functions wrap them with HKCU and the current exe, so callers did not change.
- **Uninstall.** It unregisters, removes `Software\LoreanXavier` if that is now empty, the Uninstall key, the shortcut and the Run entry, and deletes the program folder. It only ever deletes the computed install folder, and only if that folder is named `gravesnip`, never "the folder the exe is in". Settings stay unless `--purge` is given. `--purge` only removes a data folder named `gravesnip`; an override with another name (say, `%TEMP%`) is left alone and logged.
- **Deleting the running exe.** `MoveFileEx(MOVEFILE_DELAY_UNTIL_REBOOT)` needs admin rights (it writes to HKLM), so it is out. Instead, a hidden `cmd.exe` (CREATE_NO_WINDOW, working folder %TEMP%) retries `rmdir /s /q` once a second, via ping, for up to 15 s, and it is started only after the "removed" dialog closes, right before our process exits. Measured with `--quiet`: the folder is gone within 3 s. A first version started the helper before the dialog, so an interactive uninstall (Settings > Apps, which runs `UninstallString` without `--quiet`) could outlast the helper's 15 s while the dialog held the exe; fixed.
- **No Start menu AUMID property.** Toasts already get their identity from `HKCU\Software\Classes\AppUserModelId\LoreanXavier.gravesnip`, and the process does not set an explicit AUMID. Putting one on the shortcut alone could split taskbar grouping, so the shortcut has none.
- **Test overrides.** These are read only in `main`/`Layout::from_env`; the core functions take a `Layout`.
  - `GRAVESNIP_INSTALL_ROOT=<dir>` stands in for `%LOCALAPPDATA%` (programs and data) and for the Start menu.
  - `GRAVESNIP_REG_ROOT=<subkey>` replaces HKCU with `HKCU\<subkey>`. It defaults to `Software\gravesnip-test` whenever `GRAVESNIP_INSTALL_ROOT` is set, so a test can never write the real keys by forgetting it.
  - `GRAVESNIP_INSTANCE` (already in instance.rs) keeps `--quit` away from the user's running copy. With `GRAVESNIP_INSTALL_ROOT` set and no `GRAVESNIP_INSTANCE`, the installer does not stop any resident at all.
  - When `GRAVESNIP_INSTALL_ROOT` is set, a non-quiet install still does not launch the installed copy.

## Data folder (coordinator request)

- `crate::app::data_dir()` is now the one root for everything the app writes: `settings.json`, `temp`, `share`, `metrics.jsonl`, overlay prefs, the bench and diagnose outputs, and `install.log`. All ten call sites that built `local_app_data().join("gravesnip")` now use it.
- Precedence, implemented and unit tested in `gravesnip_core::settings::data_dir`:
  1. `GRAVESNIP_DATA_DIR`, if set and not empty;
  2. `data\` next to the exe, if `portable.txt` is there;
  3. `%LOCALAPPDATA%\gravesnip`.
- It is resolved once per process.
- `--purge` follows the same override.
- Checked on the hidden desktop: with `GRAVESNIP_DATA_DIR` set, the resident wrote `metrics.jsonl` there, and nothing in the real `%LOCALAPPDATA%\gravesnip` changed.
- Harness scripts should set `GRAVESNIP_DATA_DIR` to a temp folder whose last component is `gravesnip` (for example `%TEMP%\<test>\gravesnip`), so `--purge` can clean it.
- `tests/overlay/multimon.ps1` line 37 still deletes `%LOCALAPPDATA%\gravesnip\overlay.hidden-test.json` directly; it needs to follow the override. On feat/editor and feat/overlay, the call sites that build data paths are the same ones routed here, so a merge brings them all to `data_dir()`. `app::local_app_data()` stays `pub`, so a new call site that bypasses the override would still compile; check for it in review.

## Portable

- The zip holds `gravesnip.exe`, `resources.pri` and `portable.txt`.
- The marker moves the data folder to `data\` beside the exe. Only the folder moves, not the files themselves, so temp and share files do not clutter the exe's folder.
- A portable copy still registers itself as the ms-screenclip handler and writes the Run entry when it starts, because otherwise Win+Shift+S cannot reach it. `portable.txt` and the README tell the user to run `gravesnip.exe --unregister` before deleting the folder.

## Packaging script and CI

- `scripts/package.ps1` reads the version and target folder from `cargo metadata` and honours `CARGO_TARGET_DIR`. It builds with `--locked` and fails if `resources.pri` is missing or empty. It writes the setup exe, the portable zip, `SHA256SUMS` (sha256sum format, LF) and the filled-in winget manifests to `dist/`, which is gitignored.
- Ran it locally: setup exe 2,442,752 bytes, zip 1,055,549 bytes. The setup exe was started with no arguments on the hidden desktop, with `GRAVESNIP_INSTALL_ROOT` and `GRAVESNIP_REG_ROOT`, and installed everything. The installed pri was byte-identical to the build's. Running the QuietUninstallString then removed the folder and the keys.
- `ci.yml` runs on windows-latest: fmt check, clippy `-D warnings`, test, release build. `release.yml` runs on `v*` tags: check that the tag matches the crate version, test, `package.ps1`, then `softprops/action-gh-release@v2` uploads the setup exe, the zip and `SHA256SUMS`. The filled-in winget manifests are uploaded as a workflow artifact.
- **WinUI winmd in CI.** The workflows read `index.json` from nuget.org's flat container and take the newest stable 2.8.x (2.8.7 today). They download the nupkg, use `lib\uap10.0\Microsoft.UI.Xaml.winmd` (falling back to any copy of that file in the package) and export `GRAVESNIP_MUX_WINMD`.
- **makepri in CI.** A step lists `C:\Program Files (x86)\Windows Kits\10\bin\*\x64\makepri.exe` and fails if there is none. That is the same place `find_makepri` in build.rs looks.
- **Not done:** neither workflow has run, since nothing was pushed. I did not download the nupkg locally to check the winmd path inside it; the path comes from crates/gravesnip-xaml/build.rs and the brief, and the fallback search covers a different layout. The existing tests have only run on this machine; any that need a GPU or a display may behave differently on a hosted runner. The install integration test writes under `HKCU\Software\gravesnip-test\it-<pid>` on the runner and cleans up after itself.

## winget

- `packaging/winget/LoreanXavier.gravesnip/1.0.0/` holds the version, installer and defaultLocale manifests, schema 1.9.0.
  - InstallerType is `exe` with Scope `user`.
  - Silent and SilentWithProgress are `--install --quiet`, Interactive is `--install`, and UpgradeBehavior is `install`.
  - ProductCode `gravesnip` matches the Uninstall key, so winget can match the installed app.
  - It depends on the `Microsoft.UI.Xaml.2.8` winget package, which exists in the winget source.
- `InstallerSha256` is 64 zeros in the repository. `package.ps1` writes the real value into `dist/winget/<ver>/`.
- `winget validate` passes. It needs a short path, because the worktree path is past MAX_PATH; I copied the files to a short temp folder to run it.
- **Icon left out.** The `Icons` field gave "Field usage requires verified publishers", so it is commented out in the locale manifest, ready for when the publisher is verified.

## Update check

- **Request.** `crates/gravesnip/src/update.rs` uses WinRT `Windows.Web.Http.HttpClient`. The only new dependencies are two `windows` crate features (`Web_Http`, `Web_Http_Headers`), no new crates. The request goes to `https://api.github.com/repos/LoreanXavier/gravesnip/releases/latest` with `User-Agent: gravesnip/<version>`, because the API rejects requests without one.
- **Timing.** The first check runs 2 minutes after the resident starts, then the 24-hour rule is checked every hour while the resident runs. The time is saved before the request, so a failing network is not retried more than once a day either.
- **New settings fields.** `last_update_check` (unix seconds) and `update_notified` (one notification per version).
- **Pure logic in `gravesnip_core::update`, unit tested.**
  - The semver compare covers pre-releases and ignores build metadata.
  - The once-a-day rule.
  - Reading the JSON: drafts and pre-releases are ignored, and the only page the app will open is one under `https://github.com/LoreanXavier/gravesnip/releases/`.
- **Errors stay silent.** A 404 (no release yet) and any network error show nothing. A live run today returned 404, as expected; it is an `#[ignore]` test.
- **Notification.**
  - It uses `activationType="protocol"` with the release URL as `launch`, so Windows opens the page itself and no click handler is needed in app.rs.
  - The XML is unit tested.
  - The notification was not shown on screen: that would have reached the user's desktop. Whether protocol activation works from this unpackaged AUMID is therefore unverified.
- **When it does not run.** Not under `GRAVESNIP_INSTANCE`, `GRAVESNIP_TEST_QUIET` or `GRAVESNIP_NO_UPDATE_CHECK`.
- **No button.** The settings page has only the "Check for updates" toggle, with no "check now" button, so there was no button to hook up and none was added.

## WinUI 2.8 framework

- **Checked on the hidden desktop with `GRAVESNIP_NO_XAML=1`.** The resident starts and capture works, but a plain launch and `--settings` opened no window at all, silently. `ui::failed()` had no callers, so there was no fallback.
- **Added a notice.** `editor::open_home` and `editor::open_settings` now go through `install::unless_xaml_failed`, which shows one message box per process ("can't open this window… Open the instructions?") instead of nothing. Re-checked: one `#32770` dialog, no XAML window. File opens through `ui::editor` were left alone, since that file belongs to the editor work.
- **Install checks too.** `--install` checks `GetPackagesByPackageFamily("Microsoft.UI.Xaml.2.8_8wekyb3d8bbwe")`. A missing package is logged, and a non-quiet install offers the README instructions. It never fails the install.
- **Not tested:** a machine where the package is really missing; it cannot be removed here without breaking Snipping Tool.
- **README pointers.** `winget install Microsoft.UI.Xaml.2.8`, or the x64 appx on Microsoft's microsoft-ui-xaml v2.8.6 GitHub release (that release has the asset; v2.8.7 returns 404 for it). Nothing is redistributed.

## Handler after uninstall

- This was read only. The current `ms-screenclip` UserChoice on this machine is an AppX ProgId (Snipping Tool). `ms-screensketch` has none.
- Real HKCU also already holds gravesnip's own handler keys from earlier development runs. This branch did not write them, and I left them alone.
- After `--uninstall`, the gravesnip ProgIDs, Capabilities and the RegisteredApplications entry are gone, so a UserChoice that named `gravesnip.screenclip` points at nothing. Windows should then use the remaining registered handler (Snipping Tool) or show the "how do you want to open this" chooser on the next Win+Shift+S. The uninstall message and the README say this and tell the user to pick Snipping Tool if asked.
- **Unverified.** Checking it means making gravesnip the live default, and I did not change the user's default. Manual check:
  1. Pick gravesnip in Default apps.
  2. Uninstall.
  3. Press Win+Shift+S.
  4. Note whether Snipping Tool opens or the chooser appears.
  5. Update the README with what happened.

## License, icon, README

- **License.** `gh repo list LoreanXavier` shows mixed licenses, so I used MIT, Copyright (c) 2026 LoreanXavier. The workspace Cargo.toml already said MIT.
  - GPL-3.0: gravecord, pt-pc.
  - MIT: WinCompositorGuard, sh3-pc (private).
  - Other: balatro-portrait-mobile.
  - None: the rest.
- **Icon.** Replaced on 2026-12-10 by a new icon of our own design, described in docs/decisions.md: gravecord's ghost headstone redrawn in white pixel art on a teal (#0E8670) tile, framed by two yellow (#FFE066) selection corners. The sources are hand-drawn SVGs in `docs/media/icon/`, one per ICO size (16, 20, 24, 32, 40, 48) plus the 64 px master `gravesnip.svg`. `tools/make_icon.py` rasterizes them (64 and 256 come from the master at 1x and 4x) into `res/app.ico`, `res/app-256.png` and `docs/media/icon-256.png`, and copies the master to `docs/media/icon.svg`. The README and the (commented) winget icon use those two. `tools/verify_icon.py` compares the rasterizer with headless Chrome. The old blue-to-teal tile with four corner brackets and a block is gone.
- **README.** It is a draft for review. Its layout copies pt-pc: the title, the Patreon line copied byte for byte, the icon, and a `docs/demo.gif` placeholder with a TODO comment (no GIF was made). The Patreon badge text says "Support the port on Patreon", which is pt-pc's wording and does not fit gravesnip; change it if you want.
- Before writing, I checked the text against Wikipedia's "Signs of AI writing" list. It has no curly quotes or dashes, no bold inline headers, and the headings use sentence case.

### Numbers in the README and their sources

| README number | Source | Note |
|---|---|---|
| ours 21.4 ms mouse-up to clipboard (median of 8) | tests/results/bug2-ours.json | The brief says "21 ms avg"; the mean of the 8 runs is 21.9 ms. |
| original: TODO (the brief says 66 ms) | none | **Mismatch, so left as TODO.** tests/results/bug2-original.json has -1 for every run (no image within the test's window), and feature-matrix BG-02 says the original failed; the README points readers at that file. 66 ms appears in docs only as MK-04, the quick-markup Capture button. Fill in once confirmed. |
| 4K 27.4 ms median / 33.2 ms max, 50 ms budget | the brief | Not in docs; BG-02 says the 4K case is not measured on hardware. The README calls it synthetic. The original's 4K number is TODO. |
| shortcut to overlay 73.6 ms vs 122.8 ms (medians of 8) | tests/results/bug2-*.json, BG-03 | The brief rounds these to 74 and 123. |
| 100 activations, 1 process, next capture works | feature-matrix BG-01 | |
| original: 5 stuck processes, next capture failed | the brief | Not in docs or tests/results. |
| H.264/HEVC 60 fps, 0 dropped frames of 300 | the brief | Not in docs; BG-04 says the test script is not written yet. |

## Not done / left for you

- Pushing, tags, GitHub releases and the winget-pkgs PR.
- Code signing. The exe is unsigned, so SmartScreen will warn on the setup download.
- winget `Icons`, once the publisher is verified.
- Git needs `-c core.longpaths=true` in this worktree, because the winget manifest paths pass MAX_PATH.
- The feature-matrix rows IN-04, IN-05, IN-07, IN-08 and AD-10 are updated, but the summary line at the top is not: other branches edit it too. With these rows it becomes 56 implemented and 21 passing, and its "Code state" commit is stale.
