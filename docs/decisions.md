# Decisions

One line per decision, newest at the bottom.

- Toolchain: the machine default is the GNU toolchain. The project pins stable MSVC through rust-toolchain.toml and leaves the global default alone.
- Hardware gap: one 2560x1440 monitor at 100 percent. Mixed DPI, hot-plug and the 4K clipboard budget cannot be measured on real hardware here; these are simulated where possible and logged per test.
- zword: optional per the plan ("and/or"). REA (connected MCP server) and Ghidra are used instead unless a gap appears.
- Handler takeover (spike, 2026-12-10): an unpackaged HKCU registration (ProgID under Software\Classes, Capabilities\URLAssociations, RegisteredApplications) appears in Settings > Default apps and in the ms-screenclip chooser. Once chosen, real Win+Shift+S launches the handler with `ms-screenclip:///?source=HotKey` and real PrtScn with `ms-screenclip:///?source=PrintScreen`. No sparse package, signing or admin rights needed. We ship the unpackaged registration.
- The chooser lists a third handler, "Screen Snipping" (the legacy system host), next to Snipping Tool. Uninstall must hand back to whatever the user had before, defaulting to Snipping Tool.
- The spike set the default back to Snipping Tool and removed its registry keys afterwards, so the user's shortcuts kept working during development.
- UI stack: the original is WinUI 2.8 (Microsoft.UI.Xaml 2.8 framework package) on system XAML in a full-trust desktop process. The installed framework package can be loaded at runtime from an unpackaged process through the Windows 11 dynamic dependency API (TryCreatePackageDependency/AddPackageDependency in kernelbase). That gives the exact same control templates without bundling any Microsoft files, so option (a), hosted XAML, is the candidate; the spike decides.
- UI stack decided (spike passed): editor chrome and settings use hosted system XAML with WinUI 2.8 controls. The installed Microsoft.UI.Xaml.2.8 framework is loaded at runtime with TryCreatePackageDependency/AddPackageDependency, so the control templates are the same ones the original renders and nothing from Microsoft is bundled. A tiny resources.pri of our own (built by makepri) must sit beside the exe, otherwise the framework's theme resources do not resolve in an unpackaged process. Mica comes from DWM (DWMWA_SYSTEMBACKDROP_TYPE) plus IXamlSourceTransparency; BackdropMaterial does not work in islands. The editor canvas (ink, crop, zoom) is a Direct2D surface. The custom-D2D option was rejected because rebuilding WinUI controls pixel for pixel is a much larger and ongoing effort.
- Risk logged: if Microsoft.UI.Xaml.2.8 is missing on a machine, the settings and editor windows cannot open. It ships as a dependency of inbox apps (including Snipping Tool), and the installer checks for it and points to the Store package if it is missing.
- Capture backend timings on the reference machine (release, 2560x1440, median of 10): WGC 17.4 ms, DXGI duplication 8.5 ms, GDI BitBlt 16.8 ms. WGC stays first as planned; DXGI and GDI are fallbacks.

## 2026-12-10: app name, tr-TR strings, XAML thread

- **Display name.** The app calls itself "gravesnip" in its title bar, settings and toasts. It never calls itself "Snipping Tool", because it is not Microsoft's app.
- **tr-TR wording.** The reference machine has no tr-TR resource pack for Snipping Tool: the resource index holds en-US and en-GB only, and `Get-AppxPackage -PackageTypeFilter Resource` lists only the scale pack. We could not copy the original's Turkish wording, so we translated by hand using Microsoft's usual Turkish terms ("Ekran alıntısı", "pano", "Açık/Kapalı"). This is our own wording, not a verified match. Recheck on a Turkish Windows install.
- **XAML on its own thread, started lazily.**
  - System XAML and WinUI 2.8 run on a dedicated STA thread ("snip-ui"). That thread starts the first time a window is needed, or from `ui::prewarm`.
  - The capture path (resident thread, overlay, clipboard, auto-save, toast) never touches it. If the WinUI 2.8 framework package is missing or XAML fails to start, Win+Shift+S still works, and only the main and settings windows are unavailable. `GRAVESNIP_NO_XAML=1` forces that failure, for testing.
  - Measured: 36 ms from thread start to XAML ready (debug build, warm).
- **WinUI 2.8 dependency lifetime.** We create the dependency with process lifetime, because it is the least invasive option. If a future Snipping Tool stops depending on WinUI 2.8 and Windows removes the framework, XAML init fails and the fallback above applies. A file-lifetime dependency would pin the framework, but it registers state that our uninstaller would also have to clean up. Revisit if this happens.
- **Bindings.** `gravesnip-xaml` generates bindings at build time from the installed framework's (MIT licensed) Microsoft.UI.Xaml.winmd, or from the NuGet package on CI. It uses a curated list of types: 3 MB of source, about 10 s to build. The winmd is never committed. The two XAML native interop interfaces are not in windows 0.101, so we declare them ourselves.
- **Glyphs.** Every icon comes from Segoe Fluent Icons, loaded at runtime. Where the original uses its private icon font, we pick the nearest Segoe Fluent glyph. These choices are listed in docs/parity.md.
- **Our settings.** The settings page has three additions to the original's groups, each marked as ours in docs/feature-matrix.md:
  - a "Recording quality" expander under Screen recording;
  - a "Startup and updates" group;
  - a default-handler status card under Shortcuts.

## 2026-12-10: rename to gravesnip

- **Names.** snip-rs / snip_rs became gravesnip, snip-core / snip_core became gravesnip-core / gravesnip_core, and snip-xaml / snip_xaml became gravesnip-xaml / gravesnip_xaml. The `SNIP_RS_*` environment variables are now `GRAVESNIP_*`. The rename covers the exe (gravesnip.exe), the crate folders, window classes (`gravesnip.*`), the mutex and pipe, ProgIDs, Capabilities, the toast AUMID (`LoreanXavier.gravesnip`), the data folder, the install folder, the update-check repository, the winget identifier and the packaging. It is a clean cutover: the old variable names are not read as fallbacks.
- **Left as they were.** Strings that quote the original Snipping Tool keep its wording. re/ is not ours. docs/benchmarks.json kept every measured value; only its name labels changed, and docs/benchmark.svg was regenerated from it with tools/bench_chart.py. The icon artwork is unchanged; only references to it were renamed.
- **Only leftovers.** The old name now appears only in the migration code (`crates/gravesnip-core/src/legacy.rs`, `crates/gravesnip/src/legacy.rs`, the migration test in `crates/gravesnip/tests/install.rs`) and in this section. "snip-core" is a substring of "gravesnip-core", so the check is `git grep -i -P '(?<!grave)snip[-_](rs|core|xaml)'`.
- **Data migration.**
  - At resident startup, before the settings are read: if the data folder is named gravesnip, does not exist yet, and its sibling snip-rs does, the old folder moves over whole (settings.json, overlay.json, metrics, temp, share, everything).
  - Move method: a rename first. If that fails, it copies to `gravesnip.migrating` and renames that, so the new folder only ever appears complete, then deletes the old folder as far as it can. The old folder is never changed before the copy is in place.
  - While the old resident is running (its mutex exists), the folder is copied and the old one is kept, so the running copy does not lose its files.
  - The result goes to `migration.log` in the new folder.
  - Because of the sibling rule, a `GRAVESNIP_DATA_DIR` override migrates from its own sibling, never from the real profile. A test resident (`GRAVESNIP_INSTANCE`) without an override skips the data migration entirely.
  - The portable data folder (`data\` next to the exe) has the same name under both builds, so nothing moves.
- **Registration migration.**
  - `registration_is_dangling` is also true while the old registration is present, so the existing startup repair runs. The repair then:
    - removes the old ProgIDs (`snip-rs.screenclip`, `snip-rs.screensketch`, `snip-rs.image`);
    - removes `Software\LoreanXavier\snip-rs`, the `RegisteredApplications` value, the old AUMID key, the `snip-rs.image` values under OpenWithProgids and the `Run\snip-rs` entry;
    - registers gravesnip if our own registration is missing or dangling.
  - Each key or value is removed only if it carries a marker the old app wrote itself: the AUMID `LoreanXavier.snip-rs` or an exe named snip-rs.exe in the ProgID, `ApplicationName` snip-rs in Capabilities, the Capabilities path in RegisteredApplications, or snip-rs.exe in the Run command. Every removed name contains the old name. Nothing of the Snipping Tool package is touched: not its `AppX…` ProgIDs and not `Software\Classes\ms-screenclip` / `ms-screensketch`.
  - The old registration migrates even when the old exe still exists. The rule against taking over a live copy still applies, but only to another gravesnip.
  - Test residents (`GRAVESNIP_INSTANCE`) skip it, as they always skipped the repair. `--install` does the same under its registry root (`GRAVESNIP_REG_ROOT` in tests).
- **UserChoice.** It is read and never written.
  - Windows 11 26200 keeps the choice in two places: `UserChoice` (value `ProgId`) and `UserChoiceLatest\ProgId` (value `ProgId`). On the reference machine the effective one is `UserChoiceLatest`, which names `snip-rs.screenclip`, while `UserChoice` still names Snipping Tool's `AppX…` ProgID. Both are read.
  - If either names an old ProgID, the choice points at a removed ProgID once the migration runs, and Windows no longer sends Win+Shift+S to us.
  - In that case `handler_prompt_done` is reset, and on that one start the first-run prompt shows even under `--background`. The prompt opens Default apps so the user can pick gravesnip. Windows does not let an app make that choice itself.
  - Rejected: keeping the old ProgID and pointing it at gravesnip.exe. That would carry the choice over, but it leaves the old name registered for good, which the cutover is meant to end.
- **Old installation.** `--install` also removes an old per-user installation:
  - It removes the `Uninstall\snip-rs` entry, but only if its Publisher is LoreanXavier.
  - It removes the Start menu `snip-rs.lnk`.
  - It deletes `Programs\snip-rs`, but only if the folder holds snip-rs.exe and the running exe is not inside it.
  - It does none of this while the old app is running.
  - The startup repair does not delete program files. It leaves the old Uninstall entry working, and the old uninstaller cannot remove anything of gravesnip's: its `RegDeleteKey` on `Software\LoreanXavier` fails while gravesnip's key is under it.
- **Not automated.** gravesnip does not quit a running old resident: the user stops it, or the data is copied rather than moved. If an old copy is started again, it registers its keys again, and the next gravesnip start migrates them again.
