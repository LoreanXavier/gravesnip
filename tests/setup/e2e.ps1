# End-to-end setup test, from the release package to a purged uninstall,
# in a sandbox: its own install root (programs, Start menu, data), its own
# registry key under HKCU\Software\gravesnip-test, its own instance (pipe
# and mutex) and a hidden desktop for every process it starts. At the end
# it checks that the user's live registrations, Start menu shortcut,
# default and running gravesnip are exactly as they were.
#
#   1. package   scripts/package.ps1 -OutDir <scratch>
#   2. install   the downloaded setup (mark of the web), started without
#                arguments as from Downloads; the finish window comes up
#   3. run       the installed resident is up, files/registry/shortcut ok
#   4. update    the next setup (different bytes) over the running copy,
#                --quiet as winget runs it: old process gone, files swapped,
#                registry byte for byte the same, resident restarted
#   5. busy      a resident with unsaved work: setup exits 2, nothing changes
#   6. uninstall --uninstall --quiet: folder, keys and shortcut gone
#   7. purge     --uninstall --purge also removes the data folder
#
# Windows' default-app dialog and the Settings app are never opened: the
# sandboxed instance never calls them (see docs/decisions/setup.md).
# usage: powershell -File tests/setup/e2e.ps1 [-Out <dir>] [-NoBuild]
# Needs Windows PowerShell 5 (powershell.exe), cargo and makepri.
param([string]$Out = (Join-Path $env:TEMP 'gravesnip-setup-e2e'), [switch]$NoBuild, [switch]$Inner)
# reg.exe's "not found" on stderr is an answer here, not an error.
$ErrorActionPreference = 'Continue'
$repo = (Resolve-Path "$PSScriptRoot/../..").Path
$out = [IO.Path]::GetFullPath($Out)

# The keys and files of the user's own install that must not change.
$liveKeys = @(
  'HKCU\Software\Classes\gravesnip.screenclip',
  'HKCU\Software\Classes\snip-rs.screenclip',
  'HKCU\Software\LoreanXavier\gravesnip',
  'HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\ms-screenclip',
  'HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\gravesnip',
  'HKCU\Software\Microsoft\Windows\CurrentVersion\App Paths\gravesnip.exe')
$liveValues = @(
  @('HKCU\Software\RegisteredApplications', 'gravesnip'),
  @('HKCU\Software\Microsoft\Windows\CurrentVersion\Run', 'gravesnip'))
function Get-LiveState {
  $s = foreach ($k in $liveKeys) { "[$k]"; (reg query $k /s 2>$null) -join "`n" }
  $s += foreach ($v in $liveValues) { "[$($v[0])] $($v[1])"; (reg query $v[0] /v $v[1] 2>$null) -join "`n" }
  $lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'gravesnip.lnk'
  $s += "lnk " + $(if (Test-Path $lnk) { (Get-Item $lnk).LastWriteTimeUtc.Ticks } else { 'none' })
  $s -join "`n"
}
function Get-LiveResidents {
  @(Get-CimInstance Win32_Process -Filter "Name='gravesnip.exe'" |
    Where-Object { $_.ExecutablePath -and -not $_.ExecutablePath.StartsWith($out, 'OrdinalIgnoreCase') } |
    ForEach-Object { "$($_.ProcessId) $($_.ExecutablePath)" })
}

if (-not $Inner) {
  # Outer run: snapshot, run the steps on a hidden desktop, compare.
  New-Item -ItemType Directory -Force $out | Out-Null
  $before = Get-LiveState
  $residents = Get-LiveResidents
  "live residents: $($residents -join '; ')"
  $log = Join-Path $out 'e2e.log'
  $nb = if ($NoBuild) { ' -NoBuild' } else { '' }
  $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
  & $ps -NoProfile -ExecutionPolicy Bypass -File "$repo\tests\harness\run-hidden.ps1" `
    -Command "`"$ps`" -NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Inner -Out `"$out`"$nb" `
    -Log $log -Desk 'gravesnip-setup-e2e' -Cwd $repo -TimeoutSec 1800
  $code = $LASTEXITCODE
  Get-Content $log
  $after = Get-LiveState
  $fail = 0
  if ($after -ne $before) {
    "FAIL live registrations or Start menu changed"
    Compare-Object ($before -split "`n") ($after -split "`n") | Format-Table -AutoSize | Out-String -Width 200
    $fail = 1
  } else { "ok   live registrations, default and Start menu unchanged" }
  # The copies that were running at the start are still the same
  # processes, and none of their exes was started again by this test.
  # Other gravesnip processes (another test run, say) are not ours to judge.
  $now = Get-LiveResidents
  $gone = @($residents | Where-Object { $now -notcontains $_ })
  $livePaths = @($residents | ForEach-Object { ($_ -split ' ', 2)[1] })
  $restarted = @($now | Where-Object { $residents -notcontains $_ -and $livePaths -contains (($_ -split ' ', 2)[1]) })
  if ($gone.Count -or $restarted.Count) { "FAIL live residents changed: gone $($gone -join '; '), new $($restarted -join '; ')"; $fail = 1 }
  else { "ok   live residents untouched ($($residents.Count))" }
  if ($code -ne 0 -or $fail) { "E2E FAILED (steps exit $code)"; exit 1 }
  "E2E PASSED"
  exit 0
}

# ---- Inner run, on the hidden desktop. ----
. "$repo\tests\harness\HiddenDesktop.ps1"
$script:failed = 0
function Check([bool]$ok, [string]$what) {
  if ($ok) { "ok   $what" } else { "FAIL $what"; $script:failed++ }
}
function Wait-Until([scriptblock]$cond, [int]$sec = 20) {
  $end = (Get-Date).AddSeconds($sec)
  while ((Get-Date) -lt $end) { if (& $cond) { return $true }; Start-Sleep -Milliseconds 200 }
  return [bool](& $cond)
}
# Every sandbox process is started with CreateProcess (UseShellExecute off),
# never through ShellExecute: a setup carrying the mark of the web would
# otherwise go through the attachment manager and SmartScreen, which may
# show UI and look up the file online. The installer's own handling of the
# mark is what is tested here, not Windows' prompt.
function Start-Exe([string]$exe, [string]$a) {
  $si = New-Object Diagnostics.ProcessStartInfo $exe, $a
  $si.UseShellExecute = $false
  $si.WorkingDirectory = Split-Path $exe
  return [Diagnostics.Process]::Start($si)
}
function Run([string]$exe, [string[]]$a) {
  $p = Start-Exe $exe (($a | ForEach-Object { $_ }) -join ' ')
  $null = $p.Handle
  $p.WaitForExit(); return $p.ExitCode
}

# 1. Package.
$dist = Join-Path $out 'dist'
if (-not $NoBuild -or -not (Test-Path $dist)) {
  # package.ps1 is a PowerShell 7 script (cargo's progress on stderr).
  $pkgShell = if (Get-Command pwsh -ErrorAction SilentlyContinue) { 'pwsh' } else { 'powershell.exe' }
  & $pkgShell -NoProfile -ExecutionPolicy Bypass -File "$repo\scripts\package.ps1" -OutDir $dist $(if ($NoBuild) { '-NoBuild' })
  if ($LASTEXITCODE -ne 0) { "FAIL package"; exit 1 }
}
$setupSrc = Get-ChildItem $dist -Filter 'gravesnip-*-x64-setup.exe' | Select-Object -First 1
Check ($null -ne $setupSrc) "package wrote $($setupSrc.Name)"
Check (Test-Path (Join-Path $dist 'SHA256SUMS')) 'package wrote SHA256SUMS'
$yaml = Get-Content -Raw (Get-ChildItem "$dist\winget" -Recurse -Filter '*.installer.yaml' | Select-Object -First 1).FullName
Check ($yaml -match 'packageInUse' -and $yaml -notmatch 'placeholder' -and $yaml -notmatch '0{64}') 'winget manifest: hash filled in, return codes listed'

# The sandbox.
$root = Join-Path $out 'root'
if (Test-Path $root) { Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Force $root | Out-Null
$key = "Software\gravesnip-test\e2e-$PID"
$env:GRAVESNIP_INSTALL_ROOT = $root
$env:GRAVESNIP_REG_ROOT = $key
$env:GRAVESNIP_INSTANCE = "setup-e2e-$PID"
$env:GRAVESNIP_DATA_DIR = Join-Path $root 'gravesnip'
$env:GRAVESNIP_TEST_QUIET = '1'
$env:GRAVESNIP_TEST_RESTART = '1'
$env:GRAVESNIP_NO_UPDATE_CHECK = '1'
# The default as the sandboxed copy sees it (not the live one): not ours.
$env:GRAVESNIP_TEST_HANDLER = 'Microsoft.ScreenSketch_8wekyb3d8bbwe!App'
$installed = Join-Path $root 'Programs\gravesnip\gravesnip.exe'
$dir = Split-Path $installed
$lnk = Join-Path $root 'Start Menu\Programs\gravesnip.lnk'
$hk = "HKCU\$key"
function Reg-Value([string]$path, [string]$name) {
  $o = if ($name) { reg query "$hk\$path" /v $name 2>$null } else { reg query "$hk\$path" /ve 2>$null }
  if ($LASTEXITCODE -ne 0) { return $null }
  $line = $o | Where-Object { $_ -match 'REG_' } | Select-Object -First 1
  if ($line -match 'REG_\w+\s+(.*)$') { return $Matches[1].Trim() } else { return '' }
}
function Reg-Dump { (reg query $hk /s 2>$null) | Where-Object { $_ -and $_ -notmatch 'EstimatedSize' } }
# Callers wrap the result in @(): PowerShell 5 unrolls a one-item array.
function Residents { @(Get-CimInstance Win32_Process -Filter "Name='gravesnip.exe'" | Where-Object { $_.ExecutablePath -eq $installed }) }
function Pipe-Up { [bool](Get-ChildItem '\\.\pipe\' | Where-Object { $_.Name.EndsWith(".$env:GRAVESNIP_INSTANCE") }) }

try {
  # 2. Install, as a downloaded setup started from Downloads.
  $dl = Join-Path $root 'Downloads'
  New-Item -ItemType Directory -Force $dl | Out-Null
  $setup = Join-Path $dl $setupSrc.Name
  Copy-Item $setupSrc.FullName $setup
  Set-Content -Path $setup -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
  $code = Run $setup @()
  Check ($code -eq 0) "install exit code $code"
  Check (Test-Path $installed) 'installed exe'
  Check ((Get-Item (Join-Path $dir 'resources.pri')).Length -gt 0) 'resources.pri installed'
  Check (Test-Path (Join-Path $dir 'app.png')) 'app.png installed'
  $zones = @(Get-ChildItem $dir -File | Where-Object { Get-Item $_.FullName -Stream Zone.Identifier -ErrorAction SilentlyContinue })
  Check ($zones.Count -eq 0) 'no mark of the web on installed files'
  Check (Test-Path $lnk) 'Start menu shortcut (sandbox)'
  $open = "`"$installed`" `"%1`""
  Check ((Reg-Value 'Software\Classes\gravesnip.screenclip\shell\open\command' '') -eq $open) 'ms-screenclip ProgID opens the installed copy'
  Check ((Reg-Value 'Software\RegisteredApplications' 'gravesnip') -ne $null) 'RegisteredApplications'
  Check ((Reg-Value 'Software\Microsoft\Windows\CurrentVersion\Run' 'gravesnip') -eq "`"$installed`" --background") 'Run entry names the installed copy'
  Check ((Reg-Value 'Software\Microsoft\Windows\CurrentVersion\Uninstall\gravesnip' 'DisplayVersion') -ne $null) 'uninstall entry'

  # 3. Run: setup started the installed copy with its finish window.
  Check (Wait-Until { Pipe-Up }) 'resident started after install'
  $r = @(Residents)
  Check ($r.Count -eq 1 -and $r[0].CommandLine -match '--setup-done') "resident runs the installed copy with --setup-done ($($r.CommandLine))"
  Start-Sleep -Seconds 3
  $png = Join-Path $out 'e2e-finish-window.png'
  "capture $([HD]::CaptureFrame('gravesnip-setup-e2e', 'gravesnip.window', 540, 320, $png)) $png"
  $oldPid = $r[0].ProcessId
  $before = Reg-Dump

  # 4. Update over the running copy, quietly (winget).
  $next = Join-Path $dl ($setupSrc.Name -replace 'setup\.exe$', 'setup (1).exe')
  [IO.File]::WriteAllBytes($next, [IO.File]::ReadAllBytes($setupSrc.FullName) + [Text.Encoding]::ASCII.GetBytes('next version overlay'))
  Set-Content -Path $next -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
  $env:GRAVESNIP_TEST_BUSY = '1'   # inherited by the restarted resident, for step 5
  $t = Get-Date
  $code = Run $next @('--install', '--quiet')
  Remove-Item Env:GRAVESNIP_TEST_BUSY
  Check ($code -eq 0) "update exit code $code ($([int]((Get-Date) - $t).TotalMilliseconds) ms)"
  Check (-not (Get-Process -Id $oldPid -ErrorAction SilentlyContinue)) 'old resident exited'
  $same = [IO.File]::ReadAllBytes($installed).Length -eq [IO.File]::ReadAllBytes($next).Length
  Check $same 'new exe in place'
  $diff = Compare-Object @($before) @(Reg-Dump)
  Check ($null -eq $diff) "registry identical across the update ($(@($diff).Count) lines differ)"
  $left = @(Get-ChildItem $dir -Force | Where-Object { $_.Name -match '\.old\d+$' -or $_.Name -eq '.new' })
  Check ($left.Count -eq 0) "no leftovers ($($left.Name -join ', '))"
  Check (Wait-Until { @(Residents).Count -eq 1 }) 'resident restarted after a quiet update'
  $r = @(Residents)
  Check ($r.Count -eq 1 -and $r[0].CommandLine -match '--background') "restarted with --background ($($r.CommandLine))"
  Check ((@(Get-ChildItem $dir -File | Where-Object { Get-Item $_.FullName -Stream Zone.Identifier -ErrorAction SilentlyContinue })).Count -eq 0) 'no mark of the web after the update'

  # 5. Busy: the resident has unsaved work; setup leaves everything alone.
  $busyPid = $r[0].ProcessId
  $hash = (Get-FileHash $installed).Hash
  $t = Get-Date
  $code = Run $setup @('--install', '--quiet')
  Check ($code -eq 2) "busy update exit code $code (2 = packageInUse) in $([int]((Get-Date) - $t).TotalMilliseconds) ms"
  Check ([bool](Get-Process -Id $busyPid -ErrorAction SilentlyContinue)) 'busy resident still running'
  Check ((Get-FileHash $installed).Hash -eq $hash) 'exe unchanged while busy'
  # A plain --quit (what an old setup sends) still stops it.
  $null = Run $installed @('--quit')
  Check (Wait-Until { -not (Get-Process -Id $busyPid -ErrorAction SilentlyContinue) }) 'plain --quit stops it'

  # 6. Uninstall.
  $null = Start-Exe $installed '--background'
  Check (Wait-Until { Pipe-Up }) 'resident running before uninstall'
  $code = Run $installed @('--uninstall', '--quiet')
  Check ($code -eq 0) "uninstall exit code $code"
  Check (Wait-Until { -not (Test-Path $dir) } 30) 'install folder deleted after exit'
  Check (-not (Test-Path $lnk)) 'shortcut removed'
  Check ((Reg-Value 'Software\Classes\gravesnip.screenclip\shell\open\command' '') -eq $null) 'ProgID removed'
  Check ((Reg-Value 'Software\RegisteredApplications' 'gravesnip') -eq $null) 'RegisteredApplications removed'
  Check ((Reg-Value 'Software\Microsoft\Windows\CurrentVersion\Run' 'gravesnip') -eq $null) 'Run entry removed'
  Check ((Reg-Value 'Software\Microsoft\Windows\CurrentVersion\Uninstall\gravesnip' 'DisplayVersion') -eq $null) 'uninstall entry removed'
  Check (@(Residents).Count -eq 0) 'no resident left'
  Check (Test-Path $env:GRAVESNIP_DATA_DIR) 'settings kept without --purge'

  # 7. Install again, then uninstall with --purge.
  $code = Run $setup @('--install', '--quiet')
  Check ($code -eq 0) "reinstall exit code $code"
  Check (Wait-Until { Pipe-Up }) 'resident restarted by the quiet reinstall (start at sign-in is on)'
  $code = Run $installed @('--uninstall', '--quiet', '--purge')
  Check ($code -eq 0) "purge exit code $code"
  Check (Wait-Until { -not (Test-Path $dir) } 30) 'install folder deleted'
  Check (Wait-Until { -not (Test-Path $env:GRAVESNIP_DATA_DIR) } 10) 'data folder purged'
} finally {
  # Nothing of the sandbox may outlive the test.
  Residents | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
  reg delete $hk /f 2>$null | Out-Null
}
if ($script:failed) { "$($script:failed) check(s) failed"; exit 1 }
"all steps passed"
exit 0
