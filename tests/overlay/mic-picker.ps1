# The recording bar's microphone dropdown, on the hidden desktop (see
# hidden-snip.ps1), with a fake device list (GRAVESNIP_TEST_MICS): open the
# record overlay, draw a region, open the mic dropdown, pick the 2nd device
# by mouse and by keyboard, press Start. Checks the state dumps
# (state-n.txt), settings.json (recording.mic_device) and the
# test_record_region event in metrics.jsonl (the Outcome the app got).
# Also: a remembered device that is not plugged in shows the default
# checked and records from the default (mic_device null); and a mic
# plugged in or unplugged while the bar shows updates it.
# usage: mic-picker.ps1 -Exe <gravesnip.exe> -Out <dir> [-Frame <png>]
param([string]$Exe, [string]$Out, [string]$Frame)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
if (-not $Frame) {
  $Frame = Join-Path $Out 'flat-frame.png'
  $bmp = New-Object System.Drawing.Bitmap 2560, 1440
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.Clear([System.Drawing.Color]::FromArgb(30, 40, 60)); $g.Dispose()
  $bmp.Save($Frame, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}
# Throwaway registry root, own data folder per check.
$env:GRAVESNIP_REG_ROOT = 'Software\gravesnip-test\mic-picker'
$env:GRAVESNIP_TEST_MICS = '{0.0.1.00000000}.{fake-default}=Microphone (Default Fake);{0.0.1.00000000}.{fake-second}=Headset Microphone (Fake H2);{0.0.1.00000000}.{fake-third}=Line In (Fake)'
$second = '{0.0.1.00000000}.{fake-second}'
$uri = 'ms-screenclip://capture/video?user-agent=gravesnip-test'
$select = 'down,400,300;move,800,600;move,1200,800;up,1200,800;wait,400'

$fails = 0
function Get-State($dir, $n) {
  $f = Join-Path $dir "state-$n.txt"
  $h = @{ items = @{}; rows = @{} }
  if (-not (Test-Path $f)) { return $null }
  foreach ($l in Get-Content $f) {
    $k, $v = $l.Split(' ', 2)
    if ($k -eq 'item') { $p = $v.Split(' '); $h.items[$p[0]] = [int[]]$p[1..4] }
    elseif ($k -eq 'menu_item') { $p = $v.Split(' ', 6); $h.rows[[int]$p[0]] = [int[]]$p[1..4] }
    else { $h[$k] = $v }
  }
  return $h
}
function Center($r) { "$([int](($r[0] + $r[2]) / 2)),$([int](($r[1] + $r[3]) / 2))" }
function Click($at) { "down,$at;up,$at;wait,300" }
function Run-Snip($name, $script, $settings) {
  $dir = Join-Path $Out $name
  Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue
  New-Item -ItemType Directory -Force $dir | Out-Null
  $env:GRAVESNIP_DATA_DIR = Join-Path $dir 'data'
  New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
  if ($settings) { [IO.File]::WriteAllText((Join-Path $env:GRAVESNIP_DATA_DIR 'settings.json'), $settings) }
  Start-Sleep -Milliseconds 1500
  & "$PSScriptRoot/hidden-snip.ps1" -Exe $Exe -Frame $Frame -Out $dir -Uri $uri -Script $script | Out-Null
  return $dir
}
function Check($name, $ok, $why) { if ($ok) { "PASS $name" } else { "FAIL $name : $why"; $script:fails++ } }
function Get-Region($dir) {
  $m = Join-Path $dir 'data\metrics.jsonl'
  if (-not (Test-Path $m)) { return $null }
  Get-Content $m | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.event -eq 'test_record_region' } | Select-Object -Last 1
}
function Get-SavedMic($dir) {
  $f = Join-Path $dir 'data\settings.json'
  if (-not (Test-Path $f)) { return $null }
  (Get-Content -Raw $f | ConvertFrom-Json).recording.mic_device
}

# 1. Where the bar and the open menu are (layout is the same every run).
$d = Run-Snip 'layout' "$select;dump,1" $null
$s1 = Get-State $d 1
if (-not $s1 -or -not $s1.items.RecMic) { "FAIL layout : no record bar in dump"; exit 1 }
$mic = $s1.items.RecMic
Check 'mic dropdown is 56 wide' (($mic[2] - $mic[0]) -eq 56) "RecMic $($mic -join ',')"
Check 'three fake mics listed' ($s1.mics -eq "{0.0.1.00000000}.{fake-default}|$second|{0.0.1.00000000}.{fake-third}") $s1.mics
$start = Center $s1.items.RecStart
$d = Run-Snip 'menu' "$select;$(Click (Center $mic));dump,2" $null
$s2 = Get-State $d 2
Check 'dropdown opens the mic menu' ($s2.menu -eq 'Some(Mics)') $s2.menu
# The mic starts off (mic_on_by_default is false), so Mute is checked.
Check 'menu: Mute, devices, default checked' ($s2.mic_menu -eq '*Mute|*Microphone (Default Fake)|Headset Microphone (Fake H2)|Line In (Fake)') $s2.mic_menu
# Rows: 0 Mute, 1 separator, 2.. devices.
$sep = $s2.rows[1]
Check 'separator row is 3 px' (($sep[3] - $sep[1]) -eq 3) "$($sep -join ',')"
$row2 = $s2.rows[3]

# 2. Mouse: pick the 2nd device (which turns the mic on), then Start.
$d = Run-Snip 'pick-mouse' "$select;$(Click (Center $mic));$(Click (Center $row2));dump,3;$(Click $start);wait,800" $null
$s3 = Get-State $d 3
Check 'menu closes after a pick' ($s3.menu -eq 'None') $s3.menu
Check 'picked device is the choice' ($s3.mic_choice -eq $second -and $s3.mic_picked -eq $second) "$($s3.mic_choice) / $($s3.mic_picked)"
Check 'picking a device turns the mic on' ($s3.rec_mic -eq 'true') $s3.rec_mic
Check 'settings carry the id (dump)' ($s3.settings_mic_device -eq $second) $s3.settings_mic_device
Check 'settings.json recording.mic_device' ((Get-SavedMic $d) -eq $second) (Get-SavedMic $d)
$ev = Get-Region $d
Check 'Outcome carries the id' ($ev -and $ev.mic_device -eq $second -and $ev.mic -eq 1) ($ev | ConvertTo-Json -Compress)

# 3. Keyboard: Tab to the mic dropdown, Enter opens it on the checked
# entry, Down moves to the 2nd device, Enter picks it.
# Each key is a down and an up, as typed.
function Key($vk) { "key,$vk;keyup,$vk;wait,200" }
$tabs = ''
$d = Run-Snip 'focus' "$select;wait,1000;$(Key 9);dump,4;$(Key 9);dump,5;$(Key 9);dump,6" $null
$n = 0
foreach ($i in 4..6) { if ((Get-State $d $i).focus -eq 'Some(RecMic)') { $n = $i - 3; break } }
Check 'Tab reaches the mic dropdown' ($n -gt 0) 'never focused'
if ($n -gt 0) {
  $tabs = (@(Key 9) * $n) -join ';'
  $d = Run-Snip 'pick-keys' "$select;wait,1000;$tabs;$(Key 13);dump,7;$(Key 40);$(Key 13);dump,8;$(Click $start);wait,800" $null
  $s7 = Get-State $d 7; $s8 = Get-State $d 8
  Check 'Enter opens on the checked device' ($s7.menu -eq 'Some(Mics)' -and $s7.hover -eq 'Some(Menu(2))') "$($s7.menu) $($s7.hover)"
  Check 'Down+Enter picks the 2nd device' ($s8.mic_choice -eq $second) $s8.mic_choice
  $ev = Get-Region $d
  Check 'keyboard: Outcome carries the id' ($ev -and $ev.mic_device -eq $second) ($ev | ConvertTo-Json -Compress)
}

# 4. Mute from the menu: pick a device (mic on, Mute unchecked), then Mute
# turns it off and shows checked; Outcome mic 0.
$mute = Center $s2.rows[0]
$open = Click (Center $mic)
$d = Run-Snip 'mute' "$select;$open;$(Click (Center $row2));$open;dump,9;$(Click $mute);$open;dump,10;$open;$(Click $start);wait,800" $null
$s9 = Get-State $d 9; $s10 = Get-State $d 10
Check 'mic on: Mute unchecked' ($s9.mic_menu -eq 'Mute|Microphone (Default Fake)|*Headset Microphone (Fake H2)|Line In (Fake)') $s9.mic_menu
Check 'Mute turns the mic off and shows checked' ($s10.rec_mic -eq 'false' -and $s10.mic_menu -like '`*Mute|*') "$($s10.rec_mic) $($s10.mic_menu)"
$ev = Get-Region $d
Check 'muted: Outcome mic 0' ($ev -and $ev.mic -eq 0) ($ev | ConvertTo-Json -Compress)

# 5. A remembered device that is not plugged in: the default is checked and
# recorded from; the saved choice is kept for when it comes back.
$gone = '{0.0.1.00000000}.{unplugged}'
$cfg = "{`"mic_on_by_default`":true,`"recording`":{`"mic_device`":`"$gone`"}}"
$d = Run-Snip 'unplugged' "$select;$(Click (Center $mic));dump,11;$(Click (Center $mic));$(Click $start);wait,800" $cfg
$s11 = Get-State $d 11
Check 'unplugged: default shown checked' ($s11.mic_menu -eq 'Mute|*Microphone (Default Fake)|Headset Microphone (Fake H2)|Line In (Fake)') $s11.mic_menu
Check 'unplugged: saved choice kept' ($s11.mic_choice -eq $gone) $s11.mic_choice
$ev = Get-Region $d
Check 'unplugged: records the default' ($ev -and $null -eq $ev.mic_device -and $ev.mic -eq 1) ($ev | ConvertTo-Json -Compress)

# 6. One mic: the plain 32 px toggle, no menu.
$env:GRAVESNIP_TEST_MICS = '{0.0.1.00000000}.{only}=Microphone (Only)'
$d = Run-Snip 'single' "$select;dump,12" $null
$s12 = Get-State $d 12
$m1 = $s12.items.RecMic
Check 'one mic: 32 px toggle' ($m1 -and ($m1[2] - $m1[0]) -eq 32) "$($m1 -join ',')"
$d = Run-Snip 'single-click' "$select;$(Click (Center $m1));dump,13" $null
$s13 = Get-State $d 13
Check 'one mic: click toggles, no menu' ($s13.menu -eq 'None' -and $s13.rec_mic -ne $s12.rec_mic) "$($s13.menu) $($s13.rec_mic)"

# 7. Plugging and unplugging while the bar shows (GRAVESNIP_TEST_MICS_FILE
# is re-read when it changes): one mic is the toggle; a second plugged in
# makes it the dropdown; unplugging it with the menu open closes the menu
# (its rows indexed the old list) and brings the toggle back. A background
# job rewrites the file once each dump has been written.
Remove-Item Env:GRAVESNIP_TEST_MICS
$micsFile = Join-Path $Out 'mics.txt'
$one = '{0.0.1.00000000}.{fake-default}=Microphone (Default Fake)'
$both = "$one;$second=Headset Microphone (Fake H2)"
[IO.File]::WriteAllText($micsFile, $one)
$env:GRAVESNIP_TEST_MICS_FILE = $micsFile
$plugDir = Join-Path $Out 'plug'
# The job watches for this run's dumps, not a previous run's.
Remove-Item -Recurse -Force $plugDir -ErrorAction SilentlyContinue
$job = Start-Job -ArgumentList $plugDir, $micsFile, $both, $one -ScriptBlock {
  param($dir, $file, $both, $one)
  $t = [Diagnostics.Stopwatch]::StartNew()
  while (-not (Test-Path (Join-Path $dir 'state-14.txt')) -and $t.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 100 }
  [IO.File]::WriteAllText($file, $both)
  while (-not (Test-Path (Join-Path $dir 'state-16.txt')) -and $t.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 100 }
  [IO.File]::WriteAllText($file, $one)
}
# The dropdown sits where the toggle was (same left edge).
$d = Run-Snip 'plug' "$select;dump,14;wait,1500;dump,15;$(Click (Center $mic));dump,16;wait,1500;dump,17" $null
Wait-Job $job -Timeout 10 | Out-Null; Remove-Job $job -Force
Remove-Item Env:GRAVESNIP_TEST_MICS_FILE
$s14 = Get-State $d 14; $s15 = Get-State $d 15; $s16 = Get-State $d 16; $s17 = Get-State $d 17
$w = { param($s) if ($s -and $s.items.RecMic) { $s.items.RecMic[2] - $s.items.RecMic[0] } else { -1 } }
Check 'plug: one mic, 32 px toggle' ((& $w $s14) -eq 32) "$(& $w $s14) $($s14.mics)"
Check 'plug: second mic makes it the dropdown' ((& $w $s15) -eq 56 -and $s15.mics -like '*fake-second*') "$(& $w $s15) $($s15.mics)"
Check 'plug: dropdown opens with both' ($s16.menu -eq 'Some(Mics)' -and $s16.mic_menu -like '*Headset Microphone (Fake H2)') "$($s16.menu) $($s16.mic_menu)"
Check 'unplug: menu closes, toggle again' ($s17.menu -eq 'None' -and (& $w $s17) -eq 32) "$($s17.menu) $(& $w $s17)"

if ($fails) { "$fails failed"; exit 1 } else { 'all passed' }
