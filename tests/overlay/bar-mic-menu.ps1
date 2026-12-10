# The control bar's mic menu during a recording, on the hidden desktop:
# `--test-record` with SNIP_TEST_BAR_MIC=1 runs the real countdown and bar
# (headless black frames, a sine for the mic, a fake device list), posts a
# click on the mic dropdown and on the 2nd device halfway, then Stop.
# Checks the run's report, settings.json and the recording_saved event.
# Two more runs: a device picked while the recording is still starting
# (SNIP_TEST_BAR_EARLY), and a second mic plugged in mid-recording
# (GRAVESNIP_TEST_MICS_FILE rewritten by SNIP_TEST_BAR_PLUG), which turns
# the plain mic toggle into the dropdown.
# Needs Windows PowerShell 5 (powershell.exe) for the harness.
# usage: bar-mic-menu.ps1 -Exe <gravesnip.exe> -Out <dir>
param([string]$Exe, [string]$Out)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../harness/HiddenDesktop.ps1"
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$env:GRAVESNIP_INSTANCE = "bar-mic-$PID"
$env:GRAVESNIP_REG_ROOT = 'Software\gravesnip-test\bar-mic'
$env:GRAVESNIP_TEST_QUIET = '1'
$env:GRAVESNIP_TEST_MIC_SINE = '440,1x44100x16'
$env:SNIP_TEST_BAR_MIC = '1'
$default = '{0.0.1.00000000}.{fake-default}=Microphone (Default Fake)'
$second = '{0.0.1.00000000}.{fake-second}'
$two = "$default;$second=Headset Microphone (Fake H2)"
$desk = 'gravesnip-test'
[void][HD]::Open($desk)

$fails = 0
function Check($name, $ok, $why) { if ($ok) { "PASS $name" } else { "FAIL $name : $why"; $script:fails++ } }
# One recording; $setup runs first (env for this run). Returns the report,
# the data folder and the parsed metrics.
function Run-Bar($name, [scriptblock]$setup) {
  $dir = Join-Path $Out $name
  Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue
  $data = Join-Path $dir 'data'
  New-Item -ItemType Directory -Force $data | Out-Null
  # Recordings go to the data folder's temp, never the user's Videos folder.
  [IO.File]::WriteAllText((Join-Path $data 'settings.json'), '{"auto_save_recordings":false}')
  $env:GRAVESNIP_DATA_DIR = $data
  foreach ($k in 'GRAVESNIP_TEST_MICS', 'GRAVESNIP_TEST_MICS_FILE', 'SNIP_TEST_BAR_EARLY', 'SNIP_TEST_BAR_PLUG') {
    Remove-Item "Env:$k" -ErrorAction SilentlyContinue
  }
  & $setup $dir
  $mp4 = Join-Path $dir 'bar.mp4'
  $p = [HD]::Start($desk, $Exe, "--test-record 3 `"$mp4`"", (Split-Path $Exe))
  "$name pid $p"
  for ($i = 0; $i -lt 400 -and (Get-Process -Id $p -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 100 }
  Stop-Process -Id $p -Force -ErrorAction SilentlyContinue
  if (-not (Test-Path "$mp4.json")) { return @{ j = $null; data = $data; ev = @() } }
  $ev = Get-Content (Join-Path $data 'metrics.jsonl') | ForEach-Object { $_ | ConvertFrom-Json }
  return @{ j = (Get-Content -Raw "$mp4.json" | ConvertFrom-Json); data = $data; ev = $ev }
}

# 1. Two mics: pick the 2nd from the dropdown halfway.
$r = Run-Bar 'switch' { param($d) $env:GRAVESNIP_TEST_MICS = $two }
$j = $r.j; $data = $r.data
if (-not $j) { 'FAIL no report'; exit 1 }
$js = $j | ConvertTo-Json -Compress
Check 'recording started' ($j.recording) $js
Check 'dropdown opens the menu' ($j.menu_opened) $js
Check 'menu closes after a pick' ($j.menu_closed_after_pick) $js
Check 'bar records from the 2nd device' ($j.mic_device -eq $second -and $j.mic_on) $js
Check 'saved and decoded' ($j.ok -and $j.saved) $js
Check 'sine level on both channels' ($j.peak[0] -gt 0.47 -and $j.peak[1] -gt 0.47 -and $j.rms_settled[0] -gt 0.33 -and $j.rms_settled[1] -gt 0.33) $js
Check 'no silence at the end' ($j.tail_silence_ms -lt 30) $js
Check 'no hole at the switch' ($j.longest_quiet_ms -lt 30) $js
Check 'no recording left behind' (-not (Get-ChildItem (Join-Path $data 'temp') -Filter *.mp4 -ErrorAction SilentlyContinue)) 'mp4 left in data\temp'
$saved = (Get-Content -Raw (Join-Path $data 'settings.json') | ConvertFrom-Json).recording.mic_device
Check 'settings remember the pick' ($saved -eq $second) $saved
$sw = $r.ev | Where-Object { $_.event -eq 'recording_mic_switched' } | Select-Object -Last 1
Check 'switch logged during the recording' ($sw -and $sw.during_recording) ($sw | ConvertTo-Json -Compress)
$rs = $r.ev | Where-Object { $_.event -eq 'recording_saved' } | Select-Object -Last 1
Check 'both devices recorded' ($rs -and $rs.mic_sources -eq 2 -and $rs.mic_started -eq 1 -and $rs.mic_mixed_frames -gt ($rs.audio_frames - 4000)) ($rs | ConvertTo-Json -Compress)

# 2. A device picked while the recording starts is the one recorded.
$r = Run-Bar 'early' { param($d) $env:GRAVESNIP_TEST_MICS = $two; $env:SNIP_TEST_BAR_EARLY = '1' }
$j = $r.j
$js = $j | ConvertTo-Json -Compress
Check 'early: picked while starting' ($j -and $j.picked_while_starting) $js
Check 'early: recording uses the early pick' ($j -and $j.rec_mic_at_start -eq $second) $js
Check 'early: saved and decoded' ($j -and $j.ok -and $j.longest_quiet_ms -lt 30) $js

# 3. One mic, then a second is plugged in: the toggle becomes the dropdown,
# the bar widens around its centre, and the new device is picked.
$r = Run-Bar 'plug' {
  param($d)
  $f = Join-Path $d 'mics.txt'
  [IO.File]::WriteAllText($f, $default)
  $env:GRAVESNIP_TEST_MICS_FILE = $f
  $env:SNIP_TEST_BAR_PLUG = $two
}
$j = $r.j
$js = $j | ConvertTo-Json -Compress
Check 'plug: one mic shows the toggle' ($j -and -not $j.multi_before) $js
Check 'plug: two mics show the dropdown' ($j -and $j.multi_after -and ($j.bar_w_after - $j.bar_w_before) -gt 0) $js
Check 'plug: new device picked and recorded' ($j -and $j.menu_opened -and $j.mic_device -eq $second -and $j.ok) $js

if ($fails) { "$fails failed"; exit 1 } else { 'all passed' }
