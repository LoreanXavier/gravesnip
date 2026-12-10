# VISIBLE DESKTOP, REAL KEYS: this sends real Win+Shift+S to whatever app is
# the ms-screenclip default (the user's resident or Snipping Tool). Run it only
# when the user agreed to give up the screen. The hidden-desktop variant is
# tests/bugs/hidden-bugs.ps1.
# Bug 1: repeated Win+Shift+S must never leave stuck instances.
# Fires the capture activation 100 times within ~2 s, mixed with Esc presses,
# then checks: one process, no overlay windows left, and a capture still works.
# -Target ours     : launches gravesnip.exe with the same URI Windows sends
# -Target original : launches the protocol through the shell while the
#                    original Snipping Tool is the default handler
param([ValidateSet('ours','original')] [string]$Target = 'ours', [string]$Exe, [int]$Count = 100)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\harness\Input.ps1"
$uri = 'ms-screenclip:///?source=HotKey'

function Get-Procs { if ($Target -eq 'ours') { @(Get-Process gravesnip -ErrorAction SilentlyContinue) } else { @(Get-Process SnippingTool, ScreenClippingHost -ErrorAction SilentlyContinue) } }
function Get-OverlayCount {
  if ($Target -eq 'ours') { return [H]::CountWindows('gravesnip.overlay') }
  # The original's overlay is a full screen topmost window of its process.
  $n = 0
  foreach ($p in Get-Procs) { $n += [H]::CountFullscreenWindowsOf($p.Id) }
  return $n
}

$sw = [Diagnostics.Stopwatch]::StartNew()
for ($i = 0; $i -lt $Count; $i++) {
  if ($Target -eq 'ours') { Start-ScreenClip } else { Start-ScreenClip 'Microsoft.ScreenSketch_8wekyb3d8bbwe' }
  if ($i % 7 -eq 3) { [H]::Key(0x1B, $false) }
  $due = [int](($i + 1) * 2000 / $Count)
  $wait = $due - $sw.ElapsedMilliseconds
  if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
}
$fireMs = $sw.ElapsedMilliseconds
Start-Sleep -Seconds 3
$procsDuring = (Get-Procs).Count
$overlaysDuring = Get-OverlayCount
[H]::Key(0x1B, $false); Start-Sleep -Milliseconds 300; [H]::Key(0x1B, $false); Start-Sleep -Seconds 2
$procs = (Get-Procs).Count
$orphans = Get-OverlayCount

# Next capture must work: open, drag, check clipboard.
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Clipboard]::Clear()
if ($Target -eq 'ours') { Start-ScreenClip } else { Start-ScreenClip 'Microsoft.ScreenSketch_8wekyb3d8bbwe' }
Start-Sleep -Seconds 2
[H]::Down(300, 300); Start-Sleep -Milliseconds 60; [H]::Move(500, 420); Start-Sleep -Milliseconds 60; [H]::Up(500, 420)
Start-Sleep -Seconds 2
$img = [System.Windows.Forms.Clipboard]::GetImage()
$captureOk = $null -ne $img
[H]::Key(0x1B, $false)

$result = [ordered]@{
  target = $Target; activations = $Count; fire_ms = $fireMs
  processes_during = $procsDuring; overlays_during = $overlaysDuring
  processes_after = $procs; orphan_overlays = $orphans; next_capture_ok = $captureOk
  pass = ($procs -le 1 -and $orphans -eq 0 -and $captureOk)
}
$result | ConvertTo-Json
if ($Target -eq 'original') {
  # Leave the machine clean: stuck instances of the original are killed.
  Get-Process ScreenClippingHost -ErrorAction SilentlyContinue | Stop-Process -Force
}
if (-not $result.pass) { exit 1 }
