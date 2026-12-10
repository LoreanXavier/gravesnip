# VISIBLE DESKTOP: activates the capture overlay and sends Esc and mouse
# input. Run it only when the user agreed to give up the screen. The
# hidden-desktop variant is tests/bugs/hidden-bugs.ps1.
# Bug 1: repeated Win+Shift+S must never leave stuck instances.
# Fires the capture activation 100 times within ~2 s, mixed with Esc presses,
# then checks: one process, no overlay windows left, and a capture still works.
# Both targets are activated through Windows.System.Launcher with the URI the
# hotkey sends; the original is targeted by package family name.
# Esc is only sent while the target owns the foreground window (same rule for
# both), and the check capture only drags once an overlay is on screen.
# -Target original: afterwards, processes of the original that did not exist
# before the trial are killed so the next trial starts clean.
param([ValidateSet('ours','original')] [string]$Target = 'ours', [string]$Exe, [int]$Count = 100,
      [string]$OutFile)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\harness\Snip.ps1"
$prefix = Get-TargetPrefix $Target $Exe
Initialize-Probes $prefix
function Get-Procs { Get-TargetProcs $prefix }
function Get-OverlayCount { [Probe]::Forget(); [Probe]::CountOverlays($prefix) }
$before = @(Get-Procs | ForEach-Object { $_.Id })

$escSent = 0; $escSkipped = 0
$sw = [Diagnostics.Stopwatch]::StartNew()
for ($i = 0; $i -lt $Count; $i++) {
  Start-Target $Target
  if ($i % 7 -eq 3) { if (Send-EscToTarget $prefix) { $escSent++ } else { $escSkipped++ } }
  $due = [int](($i + 1) * 2000 / $Count)
  $wait = $due - $sw.ElapsedMilliseconds
  if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
}
$fireMs = $sw.ElapsedMilliseconds
Start-Sleep -Seconds 3
$procsDuring = @(Get-Procs).Count
$overlaysDuring = Get-OverlayCount
for ($k = 0; $k -lt 2; $k++) { if (Send-EscToTarget $prefix) { $escSent++ } else { $escSkipped++ }; Start-Sleep -Milliseconds 300 }
Start-Sleep -Seconds 2
$procsAfter = @(Get-Procs)
$procs = $procsAfter.Count
$orphans = Get-OverlayCount

# Next capture must work: open, drag, check clipboard.
$swc = [Diagnostics.Stopwatch]::StartNew()
Start-Target $Target
$tOverlay = [Probe]::WaitOverlay($prefix, $swc, 3000)
$captureOk = $false; $dims = ''
if ($tOverlay -ge 0) {
  Start-Sleep -Milliseconds 700
  [H]::Down(300, 300); Start-Sleep -Milliseconds 60; [H]::Move(500, 420); Start-Sleep -Milliseconds 60
  $seq = [H]::ClipSeq(); $sw2 = [Diagnostics.Stopwatch]::StartNew()
  [H]::Up(500, 420)
  if ([H]::WaitClipImage($seq, $sw2, 3000) -ge 0 -and [Probe]::ReadClip($sw2, 4000) -ge 0) { $captureOk = $true; $dims = "$([Probe]::lastW)x$([Probe]::lastH)" }
  Start-Sleep -Milliseconds 800
  if (Send-EscToTarget $prefix) { $escSent++ } else { $escSkipped++ }
  Start-Sleep -Milliseconds 300
}

$result = [ordered]@{
  target = $Target; activations = $Count; fire_ms = $fireMs
  esc_sent = $escSent; esc_skipped_not_foreground = $escSkipped
  processes_before = $before.Count; processes_during = $procsDuring; overlays_during = $overlaysDuring
  processes_after = $procs; process_ids_after = @($procsAfter | ForEach-Object { "$($_.ProcessName):$($_.Id)" })
  new_processes_after = @($procsAfter | Where-Object { $before -notcontains $_.Id } | ForEach-Object { "$($_.ProcessName):$($_.Id)" })
  orphan_overlays = $orphans
  next_capture_overlay_ms = $tOverlay; next_capture_ok = $captureOk; next_capture_dims = $dims
  pass = ($procs -le 1 -and $orphans -eq 0 -and $captureOk)
}
if ($Target -eq 'original') {
  # Leave the machine clean: instances of the original this trial created are killed.
  $killed = @()
  foreach ($p in Get-Procs) { if ($before -notcontains $p.Id) { $killed += "$($p.ProcessName):$($p.Id)"; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } }
  $result.killed_after_trial = $killed
  Start-Sleep -Milliseconds 500
  $result.orphan_overlays_after_kill = Get-OverlayCount
}
$json = $result | ConvertTo-Json -Depth 4
if ($OutFile) { [IO.File]::WriteAllText($OutFile, $json) }
$json
if (-not $result.pass) { exit 1 }
