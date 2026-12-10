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
