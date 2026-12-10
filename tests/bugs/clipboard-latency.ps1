# VISIBLE DESKTOP: sends synthetic mouse input. Run it only when the user
# agreed to give up the screen.
# Bug 2: the image must reach the clipboard right after the mouse is released,
# and the overlay must show quickly after the shortcut.
# Measured from outside the app, the same way for both targets (see
# tests/harness/Snip.ps1 for the probes):
#   activation (Windows.System.Launcher) -> overlay window visible
#   synthetic mouse-up of a 600x400 drag -> clipboard announces an image
#   synthetic mouse-up -> image bits read back (forces delayed rendering)
# The first run of a process that was idle is labelled 'cold' (-FirstKind).
param([ValidateSet('ours','original')] [string]$Target = 'ours', [string]$Exe, [int]$Runs = 10,
      [int]$StartR = 0, [string]$FirstKind = 'cold', [string]$OutFile,
      [double]$OverlayBudgetMs = 150, [double]$ClipBudgetMs = 50)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\harness\Snip.ps1"
$prefix = Get-TargetPrefix $Target $Exe
Initialize-Probes $prefix
$samples = @()
for ($r = 0; $r -lt $Runs; $r++) {
  $kind = if ($r -eq 0) { $FirstKind } else { 'warm' }
  $samples += New-Object PSObject -Property (Invoke-SnipSample $Target $prefix ($StartR + $r) $kind)
}
function Median($a) { if (-not $a) { return -1 }; $s = @($a | Sort-Object); $s[[int][math]::Floor(($s.Count - 1) / 2)] }
$show = @($samples | ForEach-Object { if ($_.overlay_visible_ms -ne $null) { $_.overlay_visible_ms } else { -1 } })
$clip = @($samples | ForEach-Object { if ($_.mouseup_to_clipboard_ms -ne $null) { $_.mouseup_to_clipboard_ms } else { -1 } })
$res = [ordered]@{
  target = $Target; runs = $Runs; exe_prefix = $prefix
  overlay_visible_ms = $show; overlay_visible_median_ms = (Median $show)
  mouseup_to_clipboard_ms = $clip; mouseup_to_clipboard_median_ms = (Median $clip)
  overlay_budget_ms = $OverlayBudgetMs; clipboard_budget_ms = $ClipBudgetMs
  samples = $samples
}
$res.pass = ($res.overlay_visible_median_ms -ge 0 -and $res.overlay_visible_median_ms -le $OverlayBudgetMs -and
             $res.mouseup_to_clipboard_median_ms -ge 0 -and $res.mouseup_to_clipboard_median_ms -le $ClipBudgetMs)
$json = $res | ConvertTo-Json -Compress -Depth 5
if ($OutFile) { [IO.File]::WriteAllText($OutFile, $json) }
$json
if (-not $res.pass) { exit 1 }
