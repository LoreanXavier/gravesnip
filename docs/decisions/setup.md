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
6. The quit message is not flushed (`FlushFileBuffers` waits until the resident reads it, which never ends if it is frozen). The bytes stay readable after setup closes its end, so a frozen resident no longer hangs setup: it gives up after the 15 s like any slow one.
7. "Is a resident running" opens the mutex (`instance::resident_running`) instead of creating it, so a resident that is starting at that moment is not turned away.

**Back-to-back setups.** Setup holds its lock until it exits, and it now returns only once the copy it started holds the resident mutex (or exited, or 10 s passed). A second setup waiting on the lock then finds a running resident to stop. Before, it looked in the gap before the new resident took the mutex, found nothing, and renamed that resident's exe aside: the first setup's build kept running from `gravesnip.exe.old0` (12 of 12 tries). Separately, when no resident answers but a `gravesnip.exe` (or `.old<n>`) from the install folder is running in this session, setup waits up to 10 s for it to become resident and then stops it. It only ever waits, never kills.

**Busy refusal.** A resident that is recording (including the countdown) or has an editor with unsaved changes does not quit. It sets the named event `Local\gravesnip.busy.v1<instance>` instead. Setup then:
- interactive: shows Retry/Cancel (`SetupBusy`);
- `--quiet`: exits with code 2.

Unsaved work is asked on the XAML thread with a 1 s timeout; a timeout counts as busy.

**Old residents.** Copies built before this change only know `--quit`. They ignore `--unless-busy` and quit, so an update over them works as before, minus the busy check. A plain `--quit` still quits a busy resident; the e2e test checks this.

## Swap with rollback

1. Every payload file (exe, resources.pri, app.png) that differs from the installed one is staged in `Programs\gravesnip\.new`. Identical files are skipped. This matters because a running resident maps resources.pri and the installed exe, and those cannot be overwritten.
2. Each changed file is then swapped: the old one is renamed to `<file>.old<n>` (a running exe can be renamed), and the staged one is renamed into place.
3. A journal records each swap. If any later step fails (another swap, registration, Run entry, shortcut, Uninstall entry), Drop renames everything back and setup returns 1.
   Before the first registry write, setup also copies every key and value it may write (`registration::Snapshot`: the three ProgIDs, the legacy aliases, `Software\LoreanXavier\gravesnip`, the AUMID key, the Uninstall key, and the `RegisteredApplications`, `Run` and `OpenWithProgids` values) and the Start menu shortcut's bytes. A failure puts exactly those back. It does not "unregister": a dev copy's registration or a legacy alias that the user's default names may have been there before, and deleting it would break Win+Shift+S.
4. On a successful commit, the asides are deleted. Any still locked are deleted by the installed copy the next time it starts (`install::clean_leftovers`). It skips that while a setup holds or waits for its mutex (`instance::setup_running`): if Win+Shift+S starts gravesnip in the middle of an update, `.new` and the asides are that setup's rollback copies.
5. `free_aside` only picks a name that does not exist yet. An earlier version reused existing aside names and could delete the copy a rollback was about to restore; the rollback unit test caught it.
6. `GRAVESNIP_TEST_FAIL_AT=<step>` injects a failure at each step. It is honoured only under a test install root. The unit test goes through every step; the integration test fails at `uninstall-entry` over a running resident and checks the old copy is back and running.

## Uninstall

Every entry of the install folder is first renamed to `<name>.del<n>`. A file held open without delete sharing cannot be renamed, so if one fails, every rename is undone and nothing is lost; the registry is not touched and the copy that was running is started again, with its resources.pri and app.png still there. Only when all renames worked are the files deleted. Before, files were deleted one by one, so a lock on app.png left a restarted copy without resources.pri, unable to open its windows.

Shortcuts are written with `SetIDList` instead of `SetPath`, and without an icon location (a shortcut shows its target's icon by default). `SetPath` expands `%NAME%`, so an install path containing, say, `%PATH%` failed (and, before the registry rollback, left its registration behind).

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
- Whether `Launch` waits for the dialog to close is not documented. On Windows 11 26200 it does: it returned after 15.6 s and 22.4 s in the real test. If it returns success in under 1.5 s (faster than anyone picks an app), the dialog is taken to be still open: the window stays in "Waiting for Windows" and keeps checking for 2 minutes (`defaults::settle_wait_ms`, unit-tested). A Close button is there in that state too, and a second click on the main button cannot open a second dialog.
- Any other error (the class is missing, the interface changed): open the `ms-settings:` page, show one line on what to pick there, and keep polling for 2 minutes while the window is open.

**Judged against the registered copy.** "Is gravesnip the default" compares the ProgId in effect with our ProgID and the aliases that resolve to the registered exe (`own_exe_at`), not `current_exe`. Otherwise a dev copy would call the installed copy "not default", and the other way round.

**Never from tests.** Anything that would land on the user's visible screen whatever desktop the caller is on goes through `headless::refuse` first: Windows' dialog (`open_picker` returns `Suppressed`), every notification, every `ShellExecute` (URLs, folders, `ms-settings:` pages, Paint). It refuses when `GRAVESNIP_TEST_QUIET`, `GRAVESNIP_INSTANCE` or `GRAVESNIP_INSTALL_ROOT` is set, and also when the process runs on any desktop other than `Default`, so a hidden-desktop test that forgets the variables is still covered. Each refusal is a `headless_refused` metric. No test, harness script or render calls the dialog. Tests inject the default with `GRAVESNIP_TEST_HANDLER` (instance only) and the window state with `GRAVESNIP_TEST_HANDLER_STATE`. The dialog call was verified once on the real desktop (see Verification), never from a test.

**Where the button is.** One window, `ui/handler.rs`, with a pure `view(context, state)` (unit-tested: every state has a way out, and the first button is the right one):
- setup's finish (`--setup-done`, "gravesnip is installed" / "updated");
- first run (replaces the old first-run prompt, which only opened Settings);
- a lost default;
- the same action from Settings > Shortcuts, where the row says "Not set yet" after a failed attempt and keeps checking for 2 minutes, like the window.

The setup finish window counts as the first-run prompt, so it is not shown twice.

## Lost-default detector

- A pure state machine, `gravesnip_core::handler::Watch`, unit-tested. When the user makes gravesnip the default from the window or from Settings, the running watch is told at once (`app::handler_became_default`), so a loss right after is not missed, and a "Don't ask again" from before is cleared: the user has just chosen gravesnip again.
  - It prompts only after the default was ours and then is not.
  - It needs two looks in a row (5 s apart), so a moment while Windows rewrites the keys is not a loss.
  - It prompts once per loss, and not again until the default has been ours in between.
  - "Don't ask again" stops it.
  - A loss while gravesnip was not running is noticed at the next start (`handler_was_default` is saved).
- Looks happen 20 s after start, hourly, and 3 s after `SHCNE_ASSOCCHANGED`, from `SHChangeNotifyRegister` on the resident's message window.
- A prompt is one toast with Fix (opens the window and the dialog) and Don't ask again. If the toast cannot be shown, the window opens instead. That includes notifications turned off: with Settings > System > Notifications off, `ToastNotifier::Show` still succeeds and `Setting` still says Enabled, so nothing appears. `toast::toasts_visible` also reads `NOC_GLOBAL_SETTING_TOASTS_ENABLED` and the app's own `Enabled` switch, and treats either one at 0 as "not shown" (unit-tested).
- It is off in test instances unless `GRAVESNIP_TEST_HANDLER` injects the default, and a prompt in any test run (`headless::active`) is only a metric. Tests can never show it.
- `SHCNE_ASSOCCHANGED` does arrive when the default is changed in Windows' dialog: in the real test the loss was a prompt 8.5 s after the change (two looks, 5 s apart).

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
- `tests/setup/render.ps1` renders the window in every state, in en-US and tr-TR, at its default size and at its minimum (440x320), on a hidden desktop.
- Real desktop test, 2026-12-11, Windows 11 Pro 26200, dev build, run with the user's go-ahead:
  1. Windows' dialog opened from Settings > Default apps; Snipping Tool picked. gravesnip saw the loss 8.5 s later (`handler_look ... step=Prompt`).
  2. No toast appeared: notifications are off on this PC. That bug is fixed (see above); the fixed build opens the window instead.
  3. "Make Win+Shift+S open gravesnip" (a real mouse click) opened "Select a default app for 'ms-screenclip' links" from gravesnip's own call. Closing it without a pick gave "Not set yet" with Try again (correct). Try again, gravesnip, Set default: Windows wrote `gravesnip.screenclip`, `handler_picker_outcome` Set, the window said "Win+Shift+S opens gravesnip".
  4. `ms-screenclip:` then opened gravesnip's overlay in 129 ms.
  - Called from a process that is not in the foreground, the dialog does not appear (OpenWith shows only a minimised placeholder). A user's click on our button gives us the foreground, and `CoAllowSetForegroundWindow` passes it on; Settings does the same with `AllowSetForegroundWindow` on OpenWith's PID (seen with Frida).
- Not verified here:
  - the `ms-settings:` fallback;
  - a toast actually showing (notifications are off on this PC);
  - SmartScreen's prompt for the unsigned setup. e2e starts every process with CreateProcess, never ShellExecute, so a setup carrying the mark of the web does not go through the attachment manager or SmartScreen there (that could show UI on the user's screen or look the file up online);
  - a real winget run;
  - an update over a resident built before this change. By reading efe4591: its `--quit` arm matches only the first argument, so `--quit --unless-busy` quits it.
