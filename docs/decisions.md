# Decisions

One line per decision, newest at the bottom.

- Toolchain: the machine default is the GNU toolchain. The project pins stable MSVC through rust-toolchain.toml and leaves the global default alone.
- Hardware gap: one 2560x1440 monitor at 100 percent. Mixed DPI, hot-plug and the 4K clipboard budget cannot be measured on real hardware here; these are simulated where possible and logged per test.
- zword: optional per the plan ("and/or"). REA (connected MCP server) and Ghidra are used instead unless a gap appears.
- Handler takeover (spike, 2026-12-10): an unpackaged HKCU registration (ProgID under Software\Classes, Capabilities\URLAssociations, RegisteredApplications) appears in Settings > Default apps and in the ms-screenclip chooser. Once chosen, real Win+Shift+S launches the handler with `ms-screenclip:///?source=HotKey` and real PrtScn with `ms-screenclip:///?source=PrintScreen`. No sparse package, signing or admin rights needed. We ship the unpackaged registration.
- The chooser lists a third handler, "Screen Snipping" (the legacy system host), next to Snipping Tool. Uninstall must hand back to whatever the user had before, defaulting to Snipping Tool.
- The spike set the default back to Snipping Tool and removed its registry keys afterwards, so the user's shortcuts kept working during development.
- UI stack: the original is WinUI 2.8 (Microsoft.UI.Xaml 2.8 framework package) on system XAML in a full-trust desktop process. The installed framework package can be loaded at runtime from an unpackaged process through the Windows 11 dynamic dependency API (TryCreatePackageDependency/AddPackageDependency in kernelbase). That gives the exact same control templates without bundling any Microsoft files, so option (a), hosted XAML, is the candidate; the spike decides.
