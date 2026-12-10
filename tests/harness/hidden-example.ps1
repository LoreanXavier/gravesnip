# Opens a snip-rs window on a hidden desktop and captures it with
# PrintWindow, cropped to the visible frame (no invisible resize borders),
# 1100x720 by default: the same frame as the reference captures in re/parity.
# Runs its own test resident (SNIP_RS_INSTANCE) on its own desktop, so the
# user's resident, its settings and other agents' test runs are left alone.
# usage: hidden-example.ps1 -Exe <snip-rs.exe> [-Args1 --settings] [-Out file.png]
#        [-Wait 5] [-W 1100] [-H 720] [-Instance parity-test] [-Desk snip-rs-parity]
param([string]$Exe, [string]$Args1 = '--settings', [string]$Out = 'tests/parity/out/hidden.png', [int]$Wait = 5,
      [int]$W = 1100, [int]$H = 720, [string]$Instance = 'parity-test', [string]$Desk = 'snip-rs-parity')
. "$PSScriptRoot/HiddenDesktop.ps1"
$env:SNIP_RS_INSTANCE = $Instance
$env:SNIP_RS_TEST_QUIET = '1'
# Own data folder: default settings, nothing of the user's read or written.
if (-not $env:SNIP_RS_DATA_DIR) { $env:SNIP_RS_DATA_DIR = Join-Path $env:TEMP 'snip-rs-parity\snip-rs' }
New-Item -ItemType Directory -Force $env:SNIP_RS_DATA_DIR | Out-Null
$exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force (Split-Path ([IO.Path]::GetFullPath($Out))) | Out-Null
$d = [HD]::Open($Desk); "desktop $d"
$p = [HD]::Start($Desk, $exe, $Args1, (Split-Path $exe)); "pid $p"
Start-Sleep -Seconds $Wait
[HD]::CaptureFrame($Desk, 'snip-rs.window', $W, $H, [IO.Path]::GetFullPath($Out))
Stop-Process -Id $p -Force -ErrorAction SilentlyContinue
