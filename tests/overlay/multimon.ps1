# Multi-monitor and mixed-DPI checks of the overlay on the hidden desktop.
# Fakes three monitors with GRAVESNIP_TEST_MONITORS (no real displays needed)
# and a matching frozen frame, then checks the snips that come out.
# usage: multimon.ps1 -Exe <gravesnip.exe> -Out <dir>
param([string]$Exe, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path

# Layout: primary 2560x1440, a 1920x1080 monitor to its right 180 px lower,
# and a 1280x1024 monitor left of it (negative x). Virtual: -1280..4480 x 0..1440.
$mons = @(
  @{ x = 0; y = 0; w = 2560; h = 1440; c = [System.Drawing.Color]::FromArgb(40, 90, 160) },
  @{ x = 2560; y = 180; w = 1920; h = 1080; c = [System.Drawing.Color]::FromArgb(150, 60, 60) },
  @{ x = -1280; y = 0; w = 1280; h = 1024; c = [System.Drawing.Color]::FromArgb(50, 130, 70) }
)
$frame = Join-Path $Out 'mm-frame.png'
$bmp = New-Object System.Drawing.Bitmap 5760, 1440
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.Clear([System.Drawing.Color]::Black)
foreach ($m in $mons) {
  $b = New-Object System.Drawing.SolidBrush $m.c
  $g.FillRectangle($b, $m.x + 1280, $m.y, $m.w, $m.h)
}
$g.Dispose(); $bmp.Save($frame, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()

# Own data folder (settings, overlay prefs, metrics, temp files), so the
# user's %LOCALAPPDATA%\gravesnip is never read or written. hidden-snip.ps1 uses the same one.
if (-not $env:GRAVESNIP_DATA_DIR) { $env:GRAVESNIP_DATA_DIR = Join-Path $env:TEMP 'gravesnip-hidden\gravesnip' }
New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
$fails = 0
function Test-Snip($name, $layout, $script, $w, $h, $checks) {
  $dir = Join-Path $Out $name
  Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue
  $env:GRAVESNIP_TEST_MONITORS = $layout
  # The previous run's instance must be gone, or the new one hands its
  # arguments to it and exits (single instance).
  Start-Sleep -Milliseconds 1500
  # Fresh prefs each run (Ctrl+E saves quick markup on).
  Remove-Item (Join-Path $env:GRAVESNIP_DATA_DIR 'overlay.hidden-test.json') -ErrorAction SilentlyContinue
  & "$PSScriptRoot/hidden-snip.ps1" -Exe $Exe -Frame $frame -Out $dir -Script $script | Out-Null
  $o = Join-Path $dir 'outcome.png'
  if (-not (Test-Path $o)) { "FAIL $name : no outcome"; $script:fails++; return }
  $img = [System.Drawing.Bitmap]::FromFile($o)
  $ok = ($img.Width -eq $w -and $img.Height -eq $h)
  $msg = "$($img.Width)x$($img.Height)"
  foreach ($c in $checks) {
    $p = $img.GetPixel($c[0], $c[1])
    if ($p.R -ne $c[2] -or $p.G -ne $c[3] -or $p.B -ne $c[4]) { $ok = $false; $msg += " px($($c[0]),$($c[1]))=$($p.R),$($p.G),$($p.B)" }
  }
  $img.Dispose()
  if ($ok) { "PASS $name $msg" } else { "FAIL $name $msg (want ${w}x$h)"; $script:fails++ }
}

$mixed = '0,0,2560,1440,96;2560,180,1920,1080,144;-1280,0,1280,1024,120'
# A drag from the primary onto the 150 % monitor: one image, both halves.
Test-Snip 'span' $mixed 'vdown,2000,600;vmove,2600,800;vmove,3000,900;vup,3000,900;wait,2500' 1000 300 @(
  @(5, 5, 40, 90, 160), @(995, 295, 150, 60, 60))
# A monitor left of the primary (negative coordinates).
Test-Snip 'negative' $mixed 'vdown,-1200,100;vmove,-400,700;vup,-400,700;wait,2500' 800 600 @(
  @(5, 5, 50, 130, 70), @(795, 595, 50, 130, 70))
# Quick markup on the 150 % monitor, then Enter.
Test-Snip 'markup150' $mixed 'key,17;key,69;keyup,17;vdown,2800,300;vmove,3600,800;vup,3600,800;key,13;wait,2500' 800 500 @(
  ,@(400, 250, 150, 60, 60))
# Primary at 150 %: full screen from the mode menu by keyboard (all monitors;
# gaps outside every monitor are white, as outside a freeform snip).
Test-Snip 'fullscreen' '0,0,2560,1440,144;2560,180,1920,1080,96;-1280,0,1280,1024,120' 'key,9;key,9;key,13;key,40;key,40;key,13;wait,2500' 5760 1440 @(
  @(10, 10, 50, 130, 70), @(1290, 10, 40, 90, 160), @(5000, 500, 150, 60, 60), @(5000, 10, 255, 255, 255))
Remove-Item Env:GRAVESNIP_TEST_MONITORS
if ($fails) { "$fails failed"; exit 1 } else { 'all passed' }
