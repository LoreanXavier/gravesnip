# Starts snip-rs with the given arguments, places its main window like the
# reference captures (frame at 200,120, 1100x720) and captures it.
param([string]$Exe, [string]$Out, [string]$Args1 = '--settings', [int]$ScrollPages = 0)
. "$PSScriptRoot/../harness/Window.ps1"
# Visible-desktop tool: prefer tests/harness/hidden-example.ps1. Only stop
# the copy this script starts (never the user's resident), and keep it apart
# from the resident with its own instance and data folder.
$full = [IO.Path]::GetFullPath($Exe)
Get-Process snip-rs -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $full } | Stop-Process -Force
$env:SNIP_RS_INSTANCE = 'parity-visible'
if (-not $env:SNIP_RS_DATA_DIR) { $env:SNIP_RS_DATA_DIR = Join-Path $env:TEMP 'snip-rs-parity\snip-rs' }
Start-Process -FilePath $Exe -ArgumentList $Args1 -WorkingDirectory (Split-Path $Exe)
$h = $null
for ($i = 0; $i -lt 60 -and -not $h; $i++) { Start-Sleep -Milliseconds 100; $h = [Win]::Find('snip-rs','snip-rs') | Select-Object -First 1 }
if (-not $h) { Write-Error 'window not found'; exit 1 }
[Win]::Place($h,200,120,1100,720); [Win]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 1200
[Win]::Capture($h, $Out)
'captured'
