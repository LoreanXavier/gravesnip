# Bugs 1 and 2 measured on the hidden desktop, for when the visible one is
# off-limits (repeat-activation.ps1 and clipboard-latency.ps1 drive it with
# SendInput). Runs a test resident (GRAVESNIP_INSTANCE=hidden-test) with a
# fixed frozen frame; activations are new processes on the hidden desktop,
# input is posted to the overlay window. The user's clipboard is never
# touched (GRAVESNIP_TEST_QUIET): the app logs a `test_clipboard_point` metric
# with its QPC time where it would set the clipboard, and this script
# compares that with the QPC time it posted the mouse-up. The clipboard
# write itself is measured by `gravesnip --bench-clipboard` in a private
# window station; add the two for mouse-up -> pasteable image.
# usage: hidden-bugs.ps1 -Exe <gravesnip.exe> -Frame <png> [-Runs 10] [-Count 100]
param([string]$Exe, [string]$Frame, [int]$Runs = 10, [int]$Count = 100,
      [double]$OverlayBudgetMs = 150, [double]$ClipBudgetMs = 50)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../harness/HiddenDesktop.ps1"
$desk = 'gravesnip-test'
$Exe = (Resolve-Path $Exe).Path
$env:GRAVESNIP_INSTANCE = 'hidden-test'
# Own data folder (settings, overlay prefs, metrics, temp files), so the
# user's %LOCALAPPDATA%\gravesnip is never read or written. A caller may set it.
if (-not $env:GRAVESNIP_DATA_DIR) { $env:GRAVESNIP_DATA_DIR = Join-Path $env:TEMP 'gravesnip-hidden\gravesnip' }
New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
$env:GRAVESNIP_TEST_FRAME = (Resolve-Path $Frame).Path
$env:GRAVESNIP_TEST_QUIET = '1'
$env:GRAVESNIP_NO_TIPS = '1'
# The capture animation stays on: the clipboard must not wait for it.
Remove-Item Env:GRAVESNIP_NO_ANIM, Env:GRAVESNIP_TEST_DUMP, Env:GRAVESNIP_TEST_MONITORS -ErrorAction SilentlyContinue
Remove-Item (Join-Path $env:GRAVESNIP_DATA_DIR 'overlay.hidden-test.json') -ErrorAction SilentlyContinue
$uri = 'ms-screenclip:///?source=HotKey'
$metrics = Join-Path $env:GRAVESNIP_DATA_DIR 'metrics.jsonl'
[void][HD]::Open($desk)

function Now-Ms { [Diagnostics.Stopwatch]::GetTimestamp() * 1000.0 / [Diagnostics.Stopwatch]::Frequency }
function Ours { @(Get-Process gravesnip -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe }) }
function Overlays { @([HD]::List($desk) | Where-Object { $_.Split("`t")[2] -eq 'gravesnip.overlay' }) }
function First-Overlay { $o = @(Overlays); if ($o.Count) { [IntPtr][long]$o[0].Split("`t")[0] } else { [IntPtr]::Zero } }
function Make-LParam($x, $y) { [IntPtr](([int]$y -shl 16) -bor ([int]$x -band 0xFFFF)) }
# Shared read: the resident may be appending at the same moment.
function Metric-Lines {
  for ($i = 0; $i -lt 20; $i++) {
    try {
      $fs = [IO.File]::Open($metrics, 'Open', 'Read', 'ReadWrite')
      try { $t = (New-Object IO.StreamReader $fs).ReadToEnd() } finally { $fs.Dispose() }
      return @($t -split "`n" | Where-Object { $_.Trim() })
    } catch [IO.FileNotFoundException] { return @() } catch { Start-Sleep -Milliseconds 5 }
  }
  @()
}
# Median of the runs that produced a number (-1 = no clipboard point in 5 s).
function Median($a) { $s = @($a | Where-Object { $_ -ge 0 } | Sort-Object); if ($s.Count) { $s[[int][math]::Floor(($s.Count - 1) / 2)] } else { -1 } }
function Wait-Overlay($ms) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.ElapsedMilliseconds -lt $ms) { $h = First-Overlay; if ($h -ne [IntPtr]::Zero) { return $h } }; [IntPtr]::Zero }
function Wait-Gone($ms) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.ElapsedMilliseconds -lt $ms -and @(Overlays).Count) { Start-Sleep -Milliseconds 20 } }

# Snips a region on overlay $h; returns ms from posting the mouse-up to the
# app's clipboard point, and the snip size.
function Snip($h, $x0, $y0, $w, $hh) {
  $n0 = (Metric-Lines).Count
  [void][HD]::PostMessage($h, 0x201, [IntPtr]1, (Make-LParam $x0 $y0)); Start-Sleep -Milliseconds 40
  [void][HD]::PostMessage($h, 0x200, [IntPtr]1, (Make-LParam ($x0 + $w / 2) ($y0 + $hh / 2))); Start-Sleep -Milliseconds 40
  [void][HD]::PostMessage($h, 0x200, [IntPtr]1, (Make-LParam ($x0 + $w) ($y0 + $hh))); Start-Sleep -Milliseconds 300
  $tUp = Now-Ms
  [void][HD]::PostMessage($h, 0x202, [IntPtr]0, (Make-LParam ($x0 + $w) ($y0 + $hh)))
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while ($sw.ElapsedMilliseconds -lt 5000) {
    $l = Metric-Lines
    if ($l.Count -lt $n0) { $n0 = 0 }   # the log was rotated
    foreach ($line in $l[$n0..($l.Count - 1)]) {
      if ($line -and $line.Contains('"test_clipboard_point"')) {
        $e = $line | ConvertFrom-Json
        return @([math]::Round($e.qpc_ms - $tUp, 2), "$([int]$e.w)x$([int]$e.h)")
      }
    }
    Start-Sleep -Milliseconds 20
  }
  $l = Metric-Lines
  $script:missLog += "miss at ($x0,$y0): overlays $(@(Overlays).Count); events " + (($l[$n0..($l.Count - 1)] | ForEach-Object { ($_ | ConvertFrom-Json).event }) -join ',')
  @(-1, '')
}

$missLog = @()
# --- Bug 2: overlay start and mouse-up -> clipboard point -------------------
$res = [ordered]@{}
$t = Now-Ms
$p = [HD]::Start($desk, $Exe, $uri, (Split-Path $Exe))
$h = Wait-Overlay 10000
$res.cold_start_overlay_ms = [math]::Round((Now-Ms) - $t, 1)
if ($h -eq [IntPtr]::Zero) { 'overlay not found'; Get-Process -Id $p -ErrorAction SilentlyContinue | Stop-Process -Force; exit 1 }
[void][HD]::PostMessage($h, 0x100, [IntPtr]0x1B, [IntPtr]0); Wait-Gone 2000
$show = @(); $clip = @(); $sizes = @()
for ($r = 0; $r -lt $Runs; $r++) {
  Start-Sleep -Milliseconds 300
  $t = Now-Ms
  [void][HD]::Start($desk, $Exe, $uri, (Split-Path $Exe))
  $h = Wait-Overlay 5000
  $show += [math]::Round((Now-Ms) - $t, 1)
  Start-Sleep -Milliseconds 500
  $c = Snip $h (200 + 10 * $r) 200 600 400
  $clip += $c[0]; $sizes += $c[1]
  Wait-Gone 2000
}
$res.overlay_visible_ms = $show
$res.overlay_visible_median_ms = Median $show
$res.mouseup_to_clipboard_point_ms = $clip
$res.mouseup_to_clipboard_point_median_ms = Median $clip
$res.snip_sizes = @($sizes | Sort-Object -Unique)
$res.missed_snips = @($clip | Where-Object { $_ -lt 0 }).Count
$res.miss_log = $missLog
# The whole 2560x1440 frame: the largest crop and copy before the clipboard.
$full = @()
for ($r = 0; $r -lt 5; $r++) {
  Start-Sleep -Milliseconds 300
  [void][HD]::Start($desk, $Exe, $uri, (Split-Path $Exe))
  $h = Wait-Overlay 5000
  Start-Sleep -Milliseconds 500
  $c = Snip $h 0 0 2559 1439
  $full += $c[0]
  Wait-Gone 2000
}
$res.full_frame_mouseup_to_clipboard_point_ms = $full
$res.full_frame_median_ms = Median $full

# --- Bug 1: repeated activation ---------------------------------------------
$sw = [Diagnostics.Stopwatch]::StartNew()
$escs = 0
for ($i = 0; $i -lt $Count; $i++) {
  [void][HD]::Start($desk, $Exe, $uri, (Split-Path $Exe))
  if ($i % 7 -eq 3) { $h = First-Overlay; if ($h -ne [IntPtr]::Zero) { [void][HD]::PostMessage($h, 0x100, [IntPtr]0x1B, [IntPtr]0); $escs++ } }
  $wait = [int](($i + 1) * 2000 / $Count) - $sw.ElapsedMilliseconds
  if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
}
$res.activations = $Count
$res.fire_ms = $sw.ElapsedMilliseconds
$res.esc_posted = $escs
Start-Sleep -Seconds 3
$res.processes_during = @(Ours).Count
$res.overlays_during = @(Overlays).Count
foreach ($k in 1..2) { $h = First-Overlay; if ($h -ne [IntPtr]::Zero) { [void][HD]::PostMessage($h, 0x100, [IntPtr]0x1B, [IntPtr]0) }; Start-Sleep -Milliseconds 300 }
Start-Sleep -Seconds 2
$res.processes_after = @(Ours).Count
$res.orphan_overlays = @(Overlays).Count
[void][HD]::Start($desk, $Exe, $uri, (Split-Path $Exe))
$h = Wait-Overlay 5000
$ok = $false
if ($h -ne [IntPtr]::Zero) { Start-Sleep -Milliseconds 500; $c = Snip $h 300 300 200 120; $ok = ($c[0] -ge 0 -and $c[1] -eq '200x120') }
$res.next_capture_ok = $ok

$res.repeat_pass = ($res.processes_after -le 1 -and $res.orphan_overlays -eq 0 -and $ok)
$res.latency_pass = ($res.overlay_visible_median_ms -ge 0 -and $res.overlay_visible_median_ms -le $OverlayBudgetMs -and
                     $res.mouseup_to_clipboard_point_median_ms -ge 0 -and $res.mouseup_to_clipboard_point_median_ms -le $ClipBudgetMs)
Ours | Stop-Process -Force -ErrorAction SilentlyContinue
$res | ConvertTo-Json
if (-not ($res.repeat_pass -and $res.latency_pass)) { exit 1 }
