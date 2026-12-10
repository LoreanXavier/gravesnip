# The control bar's mic menu during a recording, on the hidden desktop:
# `--test-record` with SNIP_TEST_BAR_MIC=1 runs the real countdown and bar
# (headless black frames, a sine for the mic, a fake device list), posts a
# click on the mic dropdown and on the 2nd device halfway, then Stop.
# Checks the run's report, settings.json and the recording_saved event.
# Needs Windows PowerShell 5 (powershell.exe) for the harness.
# usage: bar-mic-menu.ps1 -Exe <gravesnip.exe> -Out <dir>
param([string]$Exe, [string]$Out)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../harness/HiddenDesktop.ps1"
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$data = Join-Path $Out 'data'
Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $data | Out-Null
# Recordings go to the data folder's temp, never the user's Videos folder.
[IO.File]::WriteAllText((Join-Path $data 'settings.json'), '{"auto_save_recordings":false}')
$env:GRAVESNIP_INSTANCE = "bar-mic-$PID"
$env:GRAVESNIP_DATA_DIR = $data
$env:GRAVESNIP_REG_ROOT = 'Software\gravesnip-test\bar-mic'
$env:GRAVESNIP_TEST_QUIET = '1'
$env:GRAVESNIP_TEST_MIC_SINE = '440,1x44100x16'
$second = '{0.0.1.00000000}.{fake-second}'
$env:GRAVESNIP_TEST_MICS = "{0.0.1.00000000}.{fake-default}=Microphone (Default Fake);$second=Headset Microphone (Fake H2)"
$env:SNIP_TEST_BAR_MIC = '1'
$mp4 = Join-Path $Out 'bar.mp4'
Remove-Item "$mp4.json" -ErrorAction SilentlyContinue
$desk = 'gravesnip-test'
[void][HD]::Open($desk)
$p = [HD]::Start($desk, $Exe, "--test-record 3 `"$mp4`"", (Split-Path $Exe))
"pid $p"
for ($i = 0; $i -lt 400 -and (Get-Process -Id $p -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 100 }
Stop-Process -Id $p -Force -ErrorAction SilentlyContinue

$fails = 0
function Check($name, $ok, $why) { if ($ok) { "PASS $name" } else { "FAIL $name : $why"; $script:fails++ } }
if (-not (Test-Path "$mp4.json")) { 'FAIL no report'; exit 1 }
$j = Get-Content -Raw "$mp4.json" | ConvertFrom-Json
$js = $j | ConvertTo-Json -Compress
Check 'recording started' ($j.recording) $js
Check 'dropdown opens the menu' ($j.menu_opened) $js
Check 'menu closes after a pick' ($j.menu_closed_after_pick) $js
Check 'bar records from the 2nd device' ($j.mic_device -eq $second -and $j.mic_on) $js
Check 'saved and decoded' ($j.ok -and $j.saved) $js
Check 'sine level on both channels' ($j.peak[0] -gt 0.47 -and $j.peak[1] -gt 0.47 -and $j.rms_settled[0] -gt 0.33 -and $j.rms_settled[1] -gt 0.33) $js
Check 'no silence at the end' ($j.tail_silence_ms -lt 30) $js
Check 'no recording left behind' (-not (Get-ChildItem (Join-Path $data 'temp') -Filter *.mp4 -ErrorAction SilentlyContinue)) 'mp4 left in data\temp'
$saved = (Get-Content -Raw (Join-Path $data 'settings.json') | ConvertFrom-Json).recording.mic_device
Check 'settings remember the pick' ($saved -eq $second) $saved
$ev = Get-Content (Join-Path $data 'metrics.jsonl') | ForEach-Object { $_ | ConvertFrom-Json }
$sw = $ev | Where-Object { $_.event -eq 'recording_mic_switched' } | Select-Object -Last 1
Check 'switch logged during the recording' ($sw -and $sw.during_recording) ($sw | ConvertTo-Json -Compress)
$rs = $ev | Where-Object { $_.event -eq 'recording_saved' } | Select-Object -Last 1
Check 'both devices recorded' ($rs -and $rs.mic_sources -eq 2 -and $rs.mic_started -eq 1 -and $rs.mic_mixed_frames -gt ($rs.audio_frames - 4000)) ($rs | ConvertTo-Json -Compress)
if ($fails) { "$fails failed"; exit 1 } else { 'all passed' }
