# Setup decisions

Branch feat/setup, 2026-12-11. This builds on [packaging.md](packaging.md); where they differ, this file wins.

## What an update must keep

An update keeps everything Windows and the user's choice depend on:
- the ProgID `gravesnip.screenclip`;
- the install path `%LOCALAPPDATA%\Programs\gravesnip\gravesnip.exe`;
- the command string `"<path>" "%1"`;
- the RegisteredApplications name and the Capabilities key;
- the legacy aliases (`snip-rs.screenclip`).

Windows ties the user's ms-screenclip choice to the ProgID name, not to the exe. So a default chosen once keeps working across updates without being chosen again. `tests/install.rs` and `tests/setup/e2e.ps1` check that the registry under the sandbox key is the same line for line before and after an update. `EstimatedSize` is left out of that check because it follows the exe size.

## Stopping the running copy (the 1224 blocker)

Before: setup sent `--quit` and waited up to 5 s for the mutex. The mutex is released before the process has unmapped its exe, so the copy over it failed with ERROR_USER_MAPPED_FILE (1224).

Now:
1. `instance::quit_resident` connects to the pipe.
2. It takes the resident's PID with `GetNamedPipeServerProcessId` and opens the process with SYNCHRONIZE.
3. It sends `--quit --unless-busy` and waits on the process handle and the busy event together, for up to 15 s.
4. If the PID cannot be read, it falls back to waiting on the mutex.
5. A resident that does not exit in time is not killed. The swap below can rename a running exe anyway.

**Busy refusal.** A resident that is recording (including the countdown) or has an editor with unsaved changes does not quit. It sets the named event `Local\gravesnip.busy.v1<instance>` instead. Setup then:
- interactive: shows Retry/Cancel (`SetupBusy`);
- `--quiet`: exits with code 2.

Unsaved work is asked on the XAML thread with a 1 s timeout; a timeout counts as busy.

**Old residents.** Copies built before this change only know `--quit`. They ignore `--unless-busy` and quit, so an update over them works as before, minus the busy check. A plain `--quit` still quits a busy resident; the e2e test checks this.

## Swap with rollback

1. Every payload file (exe, resources.pri, app.png) that differs from the installed one is staged in `Programs\gravesnip\.new`. Identical files are skipped. This matters because a running resident maps resources.pri and the installed exe, and those cannot be overwritten.
2. Each changed file is then swapped: the old one is renamed to `<file>.old<n>` (a running exe can be renamed), and the staged one is renamed into place.
3. A journal records each swap. If any later step fails (another swap, registration, Run entry, shortcut, Uninstall entry), Drop renames everything back and setup returns 1.
4. On a successful commit, the asides are deleted. Any still locked are deleted by the installed copy the next time it starts (`install::clean_leftovers`). It skips that while a setup holds or waits for its mutex (`instance::setup_running`): if Win+Shift+S starts gravesnip in the middle of an update, `.new` and the asides are that setup's rollback copies.
5. `free_aside` only picks a name that does not exist yet. An earlier version reused existing aside names and could delete the copy a rollback was about to restore; the rollback unit test caught it.
6. `GRAVESNIP_TEST_FAIL_AT=<step>` injects a failure at each step. It is honoured only under a test install root. The unit test goes through every step; the integration test fails at `uninstall-entry` over a running resident and checks the old copy is back and running.

## After install

The policy is pure and unit-tested in `gravesnip_core::setup::after_install`:

| setup | before | starts |
|---|---|---|
| interactive | anything | `--setup-done` (the finish window), plus `--updated` if a version was installed before |
| `--quiet` | a resident was running | `--background` |
| `--quiet` | nothing running, start at sign-in on | `--background` |
| `--quiet` | nothing running, start at sign-in off | nothing |

The old behaviour was that `--quiet` starts nothing. That left winget upgrades with no resident until the next sign-in, and Win+Shift+S then started gravesnip cold. If an install fails after the resident was stopped, the old copy is restarted with `--background`.

Under a test root, the installed copy is only started when `GRAVESNIP_INSTANCE` and `GRAVESNIP_TEST_RESTART` are both set. No message box is shown under a test root unless `GRAVESNIP_TEST_DIALOGS` is set; a box would wait for a click nobody makes.

## Exit codes

| code | meaning | winget `ExpectedReturnCodes` |
|---|---|---|
| 0 | installed / uninstalled | |
| 1 | failed, previous version restored | |
| 2 | gravesnip is recording or has unsaved work | packageInUse |
| 3 | a newer version is installed (use `--force`) | downgrade |
| 4 | another setup is running (named mutex, 60 s wait) | installInProgress |

The downgrade check uses the Uninstall key's DisplayVersion. It runs before the resident is stopped, so a refused downgrade leaves everything running.

## Smaller fixes from the audit

- **Mark of the web.** The setup itself carries `Zone.Identifier` when it is downloaded. Copying the exe carried that stream into the install folder, so the installed copy was still marked as downloaded from the internet when Windows started it. The stream is stripped from every installed file.
- **Download names.** `gravesnip-1.0.0-x64-setup (1).exe` and `...-setup[1].exe` (browser second downloads) are recognised as setup names (`is_setup_stem`).
- **Run entry.** `set_start_at_login` used to write the current exe. A dev or portable copy started once would then take over sign-in from the installed copy. It now names the registered copy (`own_exe_at`), and the current exe only when none is registered.
- **Uninstall order.** Files are removed first, the exe last. If any file is still in use, uninstall stops with "in use" and the registry is untouched, so a half-uninstalled state with a working exe and no registration cannot happen. Registry keys go only after the files.
- **Delete helper.** The hidden `cmd` that removes the folder after we exit reads the folder from the `GRAVESNIP_DELETE_DIR` environment variable (`!GRAVESNIP_DELETE_DIR!` with delayed expansion), so no path is ever parsed as part of a command line.
- **`--register` / `--unregister`** honour `GRAVESNIP_REG_ROOT`, so a test can register a dev copy into a sandbox. `--unregister` stops a resident with the same `quit_resident`. Under a REG_ROOT it does this only when an instance is set.
- **Shell notification.** `SHChangeNotify(SHCNE_ASSOCCHANGED)` is sent only when HKCU itself was written, not for a test key.

## One-click default

The user's choice for `ms-screenclip` lives in `UserChoice` / `UserChoiceLatest`. A hash protects it, and the UCPD driver blocks writes to it. gravesnip never writes those keys or computes that hash, and never touches the Snipping Tool package. Only the user can choose, so the job is to make that one click.

**What Windows offers.**
- `SHOpenWithDialog` with OAIF_* flags no longer sets protocol defaults on Windows 10 and later; Microsoft's documentation says so.
- The documented route is `ms-settings:defaultapps?registeredAppUser=gravesnip`. It opens the Default apps page for gravesnip, where the user still has to find MS-SCREENCLIP and pick gravesnip: two to three clicks.
- The page itself does better. Its MS-SCREENCLIP row opens a small "Select a default app for MS-SCREENCLIP links" dialog.

**How the Settings page does it.** Static analysis only of the local `C:\Windows\System32\Windows.UI.AppDefaults.dll` (capstone + pefile). Nothing was run.
- It reads the CLSID from `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OpenWith\OpenWithLauncher`: `{e44e9428-bdbc-4987-a099-40dc8fd255e7}`, "Execute Unknown", LocalServer32 OpenWith.exe.
- It calls `CoCreateInstance(..., CLSCTX_LOCAL_SERVER)`, queries IID `{6A283FE2-ECFA-4599-91C4-E80957137B26}` and calls `CoAllowSetForegroundWindow`.
- It then calls vtable slot 3 (offset 0x18), `Launch(hwnd, path, flags)`.
- For a protocol row, `path` is the protocol plus `":"` (the string at RVA 0x5bbfc) and `flags` is 0x200c. For a file type, `path` is the extension and `flags` is 0x2004; Chromium passes the same 0x2004.

`defaults::open_picker` makes exactly that call with `"ms-screenclip:"` and 0x200c. It is the same dialog the user would reach from Settings, so the user still makes the choice. The CLSID is read from the same registry value, with the known value as fallback. Unit tests cover the argument string, the flags, the CLSID parsing and the vtable offset.

**After the dialog.** The outcome is judged by re-checking the default, not by the HRESULT. A success code only says the dialog ran: picking another app is success too, and Cancel returns 0x800704C7.
- The dialog returned or was cancelled: poll `is_default_handler()` for up to 3 s, giving Set or NotSet.
- Any other error (the class is missing, the interface changed): open the `ms-settings:` page, show one line on what to pick there, and keep polling for 2 minutes while the window is open.

**Judged against the registered copy.** "Is gravesnip the default" compares the ProgId in effect with our ProgID and the aliases that resolve to the registered exe (`own_exe_at`), not `current_exe`. Otherwise a dev copy would call the installed copy "not default", and the other way round.

**Never from tests.** `open_picker` returns `Suppressed` whenever `GRAVESNIP_INSTANCE` or `GRAVESNIP_TEST_QUIET` is set. No test, harness script or render calls it. Tests inject the default with `GRAVESNIP_TEST_HANDLER` (instance only) and the window state with `GRAVESNIP_TEST_HANDLER_STATE`. **The dialog call itself is unverified by design.** It was never invoked on this PC; the user verifies it with one click.

**Where the button is.** One window, `ui/handler.rs`, with a pure `view(context, state)` (unit-tested: every state has a way out, and the first button is the right one):
- setup's finish (`--setup-done`, "gravesnip is installed" / "updated");
- first run (replaces the old first-run prompt, which only opened Settings);
- a lost default;
- the same action from Settings > Shortcuts, where the row says "Not set yet" after a failed attempt.

The setup finish window counts as the first-run prompt, so it is not shown twice.

## Lost-default detector

- A pure state machine, `gravesnip_core::handler::Watch`, unit-tested:
  - It prompts only after the default was ours and then is not.
  - It needs two looks in a row (5 s apart), so a moment while Windows rewrites the keys is not a loss.
  - It prompts once per loss, and not again until the default has been ours in between.
  - "Don't ask again" stops it.
  - A loss while gravesnip was not running is noticed at the next start (`handler_was_default` is saved).
- Looks happen 20 s after start, hourly, and 3 s after `SHCNE_ASSOCCHANGED`, from `SHChangeNotifyRegister` on the resident's message window.
- A prompt is one toast with Fix (opens the window and the dialog) and Don't ask again. If the toast cannot be shown, the window opens instead.
- It is off in test instances unless `GRAVESNIP_TEST_HANDLER` injects the default, and a prompt under `GRAVESNIP_TEST_QUIET` is only a metric. Tests can never show it.
- Whether `SHCNE_ASSOCCHANGED` arrives when the user changes the default in Settings has not been measured; the hourly look covers it if not.

## No keyboard hook (this round)

A low-level keyboard hook for Win+Shift+S would make the default irrelevant, but it was left out:
- it runs in every keystroke's path, so a stall in our process delays all typing;
- Windows removes hooks that time out (LowLevelHooksTimeout);
- anti-cheat software in games can flag global hooks, and the user games on this PC;
- the hook would have to swallow the shell's own Win+Shift+S handling, and the default would still be needed for Print Screen and for `ms-screenclip:` links.

The protocol handler is the supported route. Revisit only if the one-click dialog turns out not to work.

## Verification

- `cargo test --workspace --locked` runs on a hidden desktop through `tests/harness/run-hidden.ps1`. The installer and integration tests start real processes, and none of them may show on the user's screen.
- `tests/setup/e2e.ps1`: package → install a downloaded setup (Zone.Identifier set, no arguments) → resident with the finish window → quiet update over the running copy → busy refusal → uninstall → reinstall and `--purge`. All of it runs in a sandbox install root, registry key and instance on a hidden desktop. It then checks that the live HKCU keys, the live Start menu shortcut, the live default and the live residents are unchanged.
- `tests/setup/render.ps1` renders the window in every state, in en-US and tr-TR, on a hidden desktop.
- Not verified here:
  - the dialog call;
  - the `ms-settings:` fallback;
  - toasts;
  - `SHCNE_ASSOCCHANGED` delivery;
  - SmartScreen's prompt for the unsigned setup. e2e starts every process with CreateProcess, never ShellExecute, so a setup carrying the mark of the web does not go through the attachment manager or SmartScreen there (that could show UI on the user's screen or look the file up online);
  - a real winget run;
  - an update over a resident built before this change. By reading efe4591: its `--quit` arm matches only the first argument, so `--quit --unless-busy` quits it.
