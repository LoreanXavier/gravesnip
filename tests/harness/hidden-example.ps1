# Opens a gravesnip window on a hidden desktop and captures it with
# PrintWindow, cropped to the visible frame (no invisible resize borders),
# 1100x720 by default: the same frame as the reference captures in re/parity.
# Runs its own test resident (GRAVESNIP_INSTANCE) on its own desktop, so the
# user's resident, its settings and other agents' test runs are left alone.
# usage: hidden-example.ps1 -Exe <gravesnip.exe> [-Args1 --settings] [-Out file.png]
#        [-Wait 5] [-W 1100] [-H 720] [-Instance parity-test] [-Desk gravesnip-parity]
param([string]$Exe, [string]$Args1 = '--settings', [string]$Out = 'tests/parity/out/hidden.png', [int]$Wait = 5,
      [int]$W = 1100, [int]$H = 720, [string]$Instance = 'parity-test', [string]$Desk = 'gravesnip-parity')
. "$PSScriptRoot/HiddenDesktop.ps1"
$env:GRAVESNIP_INSTANCE = $Instance
$env:GRAVESNIP_TEST_QUIET = '1'
# Own data folder: default settings, nothing of the user's read or written.
# A folder the caller sets is left for the app to create, so a caller can
# test the data migration from the old name (see docs/decisions.md).
if (-not $env:GRAVESNIP_DATA_DIR) {
  $env:GRAVESNIP_DATA_DIR = Join-Path $env:TEMP 'gravesnip-parity\gravesnip'
  New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
}
$exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force (Split-Path ([IO.Path]::GetFullPath($Out))) | Out-Null
$d = [HD]::Open($Desk); "desktop $d"
$p = [HD]::Start($Desk, $exe, $Args1, (Split-Path $exe)); "pid $p"
Start-Sleep -Seconds $Wait
[HD]::CaptureFrame($Desk, 'gravesnip.window', $W, $H, [IO.Path]::GetFullPath($Out))
Stop-Process -Id $p -Force -ErrorAction SilentlyContinue
