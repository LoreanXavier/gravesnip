# Regression checks for quick markup with an open flyout or menu, on the
# hidden desktop (see hidden-snip.ps1): a press on the selection closes the
# flyout AND draws from that same press, with the colour just picked; a
# press on another bar button closes it and acts in the same click.
# Reads the state dumps (state-n.txt) and the snip (outcome.png).
# usage: markup-flyouts.ps1 -Exe <gravesnip.exe> -Out <dir> [-Frame <png>]
param([string]$Exe, [string]$Out, [string]$Frame)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
if (-not $env:GRAVESNIP_DATA_DIR) { $env:GRAVESNIP_DATA_DIR = Join-Path $env:TEMP 'gravesnip-hidden\gravesnip' }
New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
if (-not $Frame) {
  # A plain dark frame, so stroke colours read back exactly.
  $Frame = Join-Path $Out 'flat-frame.png'
  $bmp = New-Object System.Drawing.Bitmap 2560, 1440
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.Clear([System.Drawing.Color]::FromArgb(30, 40, 60)); $g.Dispose()
  $bmp.Save($Frame, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}

# Selection 400,300-1200,800 (client px, 100 %); its markup bar is at y 832.
$markup = 'key,17;key,69;keyup,69;keyup,17;wait,200;down,400,300;move,800,600;move,1200,800;up,1200,800;wait,400'
$pen = '732,832'; $hl = '772,832'; $shapes = '852,832'; $undo = '940,832'; $capture = '590,832'
# A horizontal stroke across the selection: outcome row 100, x 100..500.
$stroke = 'down,500,400;move,600,400;move,700,400;move,800,400;move,900,400;up,900,400;wait,200'
function Click($at) { "down,$at;up,$at;wait,250" }

$fails = 0
function Get-State($dir, $n) {
  $f = Join-Path $dir "state-$n.txt"
  $h = @{}; $h.strokes_list = @()
  if (-not (Test-Path $f)) { return $null }
  foreach ($l in Get-Content $f) {
    if ($l.StartsWith('stroke ')) { $h.strokes_list += $l } else { $k, $v = $l.Split(' ', 2); $h[$k] = $v }
  }
  return $h
}
# Is a pixel near (x, y0..y0+6) of outcome.png within 40 of rgb?
function Has-Color($dir, $x, $y0, $rgb) {
  $o = Join-Path $dir 'outcome.png'
  if (-not (Test-Path $o)) { return $false }
  $img = [System.Drawing.Bitmap]::FromFile($o)
  try {
    for ($y = $y0 - 3; $y -le $y0 + 3; $y++) {
      $p = $img.GetPixel($x, $y)
      if ([Math]::Abs($p.R - $rgb[0]) + [Math]::Abs($p.G - $rgb[1]) + [Math]::Abs($p.B - $rgb[2]) -le 40) { return $true }
    }
    return $false
  } finally { $img.Dispose() }
}
function Run-Check($name, $script, [scriptblock]$verify) {
  $dir = Join-Path $Out $name
  Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue
  New-Item -ItemType Directory -Force $dir | Out-Null
  # The previous instance must be gone (single instance), prefs fresh.
  Start-Sleep -Milliseconds 1500
  Remove-Item (Join-Path $env:GRAVESNIP_DATA_DIR 'overlay.hidden-test.json') -ErrorAction SilentlyContinue
  & "$PSScriptRoot/hidden-snip.ps1" -Exe $Exe -Frame $Frame -Out $dir -Script $script | Out-Null
  $r = & $verify $dir
  if ($r -eq 'ok') { "PASS $name" } else { "FAIL $name : $r"; $script:fails++ }
}

# Pen flyout open, red picked, then a drag on the selection: one red stroke.
Run-Check 'pen-flyout-draw' "$markup;$(Click $pen);dump,1;$(Click '712,890');dump,2;$stroke;dump,3;$(Click $capture);wait,2500" {
  param($d)
  $s1 = Get-State $d 1; $s2 = Get-State $d 2; $s3 = Get-State $d 3
  if (-not $s3) { return 'no dump' }
  if ($s1.flyout -ne 'Some(Pen)') { return "flyout did not open ($($s1.flyout))" }
  if ($s2.pen_color -ne '2' -or $s2.flyout -ne 'Some(Pen)') { return "swatch: pen_color $($s2.pen_color), flyout $($s2.flyout)" }
  if ($s3.strokes -ne '1') { return "strokes $($s3.strokes) after the press (want 1)" }
  if ($s3.flyout -ne 'None') { return "flyout still open" }
  if ($s3.strokes_list[0] -notmatch 'color FFE81224') { return "stroke colour: $($s3.strokes_list[0])" }
  if (-not (Has-Color $d 300 100 @(232, 18, 36))) { return 'no red stroke in outcome.png' }
  'ok'
}
# Highlighter flyout: select it, open its flyout, pick the second colour, draw.
Run-Check 'highlighter-flyout-draw' "$markup;$(Click $hl);$(Click $hl);dump,1;$(Click '712,890');dump,2;$stroke;dump,3;key,27" {
  param($d)
  $s1 = Get-State $d 1; $s2 = Get-State $d 2; $s3 = Get-State $d 3
  if (-not $s3) { return 'no dump' }
  if ($s1.flyout -ne 'Some(Highlighter)') { return "flyout did not open ($($s1.flyout))" }
  if ($s3.strokes -ne '1' -or $s3.flyout -ne 'None') { return "strokes $($s3.strokes), flyout $($s3.flyout)" }
  $want = @('FFFF00', '00FF00', '00FFFF', 'FF00FF', 'FF8C00', '6EB4FF')[[int]$s2.highlighter_color]
  if ($s3.strokes_list[0] -notmatch "highlighter true" -or $s3.strokes_list[0] -notmatch "color ..$want") { return "stroke: $($s3.strokes_list[0]) (want ..$want)" }
  'ok'
}
# Shapes menu open, then a drag on the selection: the menu closes and the
# pen draws from the same press.
Run-Check 'shapes-menu-draw' "$markup;$(Click $shapes);dump,1;$stroke;dump,2;key,27" {
  param($d)
  $s1 = Get-State $d 1; $s2 = Get-State $d 2
  if (-not $s2) { return 'no dump' }
  if ($s1.menu -ne 'Some(Shapes)') { return "menu did not open ($($s1.menu))" }
  if ($s2.strokes -ne '1' -or $s2.menu -ne 'None') { return "strokes $($s2.strokes), menu $($s2.menu)" }
  'ok'
}
# Pen flyout open, then Undo: one click closes the flyout and undoes.
Run-Check 'flyout-other-button' "$markup;$stroke;$(Click $pen);dump,1;$(Click $undo);dump,2;key,27" {
  param($d)
  $s1 = Get-State $d 1; $s2 = Get-State $d 2
  if (-not $s2) { return 'no dump' }
  if ($s1.flyout -ne 'Some(Pen)' -or $s1.strokes -ne '1') { return "setup: flyout $($s1.flyout), strokes $($s1.strokes)" }
  if ($s2.flyout -ne 'None' -or $s2.strokes -ne '0') { return "after Undo: flyout $($s2.flyout), strokes $($s2.strokes)" }
  'ok'
}
if ($fails) { "$fails failed"; exit 1 } else { 'all passed' }
