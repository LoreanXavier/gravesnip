# Bug 2: the image must reach the clipboard right after the mouse is released,
# and the overlay must show quickly after the shortcut.
# Measured from outside the app, the same way for both targets:
#   activation -> overlay window visible
#   synthetic mouse-up -> clipboard holds an image format
param([ValidateSet('ours','original')] [string]$Target = 'ours', [string]$Exe, [int]$Runs = 10,
      [double]$OverlayBudgetMs = 150, [double]$ClipBudgetMs = 50)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\harness\Input.ps1"
$uri = 'ms-screenclip:///?source=HotKey'
$show = @(); $clip = @()
for ($r = 0; $r -lt $Runs; $r++) {
  $pid0 = 0
  if ($Target -eq 'original') { $pid0 = (Get-Process SnippingTool -ErrorAction SilentlyContinue | Sort-Object StartTime | Select-Object -First 1).Id }
  $sw = [Diagnostics.Stopwatch]::StartNew()
  # Both apps are activated through Windows.System.Launcher. Ours must be the
  # ms-screenclip default; the original is targeted by package family name.
  if ($Target -eq 'ours') {
    Start-ScreenClip
    $t = [H]::WaitWindow('gravesnip.overlay', 0, $sw, 5000)
  } else {
    Start-ScreenClip 'Microsoft.ScreenSketch_8wekyb3d8bbwe'
    $t = -1
    while ($sw.ElapsedMilliseconds -lt 5000 -and $t -lt 0) {
      foreach ($p in Get-Process SnippingTool -ErrorAction SilentlyContinue) { if ([H]::CountFullscreenWindowsOf($p.Id) -gt 0) { $t = $sw.Elapsed.TotalMilliseconds } }
    }
  }
  $show += $t
  Start-Sleep -Milliseconds 700   # let the overlay settle and take input
  $x0 = 200 + 10 * $r; $y0 = 200
  [H]::Down($x0, $y0); Start-Sleep -Milliseconds 40; [H]::Move($x0 + 300, $y0 + 200); Start-Sleep -Milliseconds 40
  [H]::Move($x0 + 600, $y0 + 400); Start-Sleep -Milliseconds 40
  $seq = [H]::ClipSeq()
  $sw2 = [Diagnostics.Stopwatch]::StartNew()
  [H]::UpNow($x0 + 600, $y0 + 400)
  $clip += [H]::WaitClipImage($seq, $sw2, 5000)
  Start-Sleep -Milliseconds 1500
  # Close whatever opened after the snip (toast stays, editor windows do not).
  [H]::Key(0x1B, $false); Start-Sleep -Milliseconds 300
}
function Median($a) { $s = $a | Sort-Object; $s[[int][math]::Floor(($s.Count - 1) / 2)] }
$res = [ordered]@{
  target = $Target; runs = $Runs
  overlay_visible_ms = $show; overlay_visible_median_ms = (Median $show)
  mouseup_to_clipboard_ms = $clip; mouseup_to_clipboard_median_ms = (Median $clip)
  overlay_budget_ms = $OverlayBudgetMs; clipboard_budget_ms = $ClipBudgetMs
}
$res.pass = ($res.overlay_visible_median_ms -ge 0 -and $res.overlay_visible_median_ms -le $OverlayBudgetMs -and
             $res.mouseup_to_clipboard_median_ms -ge 0 -and $res.mouseup_to_clipboard_median_ms -le $ClipBudgetMs)
$res | ConvertTo-Json -Compress
if (-not $res.pass) { exit 1 }
