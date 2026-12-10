# Captures the home window and the settings page on the hidden desktop
# (hidden-example.ps1) and compares each with the reference capture of the
# original in re/parity (compare.py). See docs/parity.md.
# The test resident gets its own data folder with the toggle states of the
# reference captures (dark theme, "Ask to save" off), so the comparison is
# about layout, not about the user's settings.
# usage: run-parity.ps1 -Exe <gravesnip.exe> -Ref <re/parity dir> -Out <dir> [-Only home,top,...]
param([string]$Exe, [string]$Ref, [string]$Out, [string[]]$Only)
$ErrorActionPreference = 'Stop'
$Only = @($Only | ForEach-Object { $_ -split "," } | Where-Object { $_ })
New-Item -ItemType Directory -Force $Out | Out-Null
$env:GRAVESNIP_DATA_DIR = Join-Path $env:TEMP 'gravesnip-parity\gravesnip'
New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
$compare = Join-Path $PSScriptRoot 'compare.py'
# name, reference, arguments, scroll offset (DIP), home kind
$screens = @(
  @('home', 'main-empty-dark-100.png', '', $null, 'record'),
  @('top', 'settings-dark-100-top.png', '--settings', '0', $null),
  @('p1', 'settings-dark-100-p1.png', '--settings', '516', $null),
  @('p2', 'settings-dark-100-p2.png', '--settings', '100000', $null),
  @('p3', 'settings-dark-100-p3.png', '--settings', '100000', $null)
)
foreach ($s in $screens) {
  if ($Only -and $Only -notcontains $s[0]) { continue }
  Set-Content -Path (Join-Path $env:GRAVESNIP_DATA_DIR 'settings.json') -Value '{"theme":"dark","ask_to_save_edited":false}' -Encoding ascii
  if ($s[3]) { $env:GRAVESNIP_TEST_SCROLL = $s[3] } else { Remove-Item Env:GRAVESNIP_TEST_SCROLL -ErrorAction SilentlyContinue }
  if ($s[4]) { $env:GRAVESNIP_TEST_HOME = $s[4] } else { Remove-Item Env:GRAVESNIP_TEST_HOME -ErrorAction SilentlyContinue }
  $png = Join-Path $Out "$($s[0]).png"
  Start-Sleep -Milliseconds 1500
  & "$PSScriptRoot/../harness/hidden-example.ps1" -Exe $Exe -Args1 $s[2] -Out $png | Out-Null
  $r = & python -I $compare $png (Join-Path $Ref $s[1]) (Join-Path $Out "$($s[0])-diff.png") --ignore 0,0,200,32
  "$($s[0])`t$r"
}
Remove-Item Env:GRAVESNIP_TEST_SCROLL, Env:GRAVESNIP_TEST_HOME -ErrorAction SilentlyContinue
