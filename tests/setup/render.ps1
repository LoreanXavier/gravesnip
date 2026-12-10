# Renders the Win+Shift+S window (setup finish, first run, lost default)
# in every state and both languages on a hidden desktop, as PNGs.
# Windows' own dialog is never opened: a test instance never calls it, and
# GRAVESNIP_TEST_HANDLER_STATE puts the window straight into a state.
# Each one at the window's default size (540x320) and at its minimum
# (440x320, MIN_SIZE in ui/handler.rs), where no text may be cut off.
# usage: render.ps1 -Exe <gravesnip.exe> [-Out tests/setup/out]
param([Parameter(Mandatory)][string]$Exe, [string]$Out = 'tests/setup/out')
. "$PSScriptRoot/../harness/HiddenDesktop.ps1"
$exe = (Resolve-Path $Exe).Path
$out = [IO.Path]::GetFullPath($Out)
New-Item -ItemType Directory -Force $out | Out-Null
$desk = 'gravesnip-setup-render'
[HD]::Open($desk) | Out-Null
$env:GRAVESNIP_TEST_QUIET = '1'
$env:GRAVESNIP_NO_UPDATE_CHECK = '1'
# Not the default (an injected value; the live default is not read).
$env:GRAVESNIP_TEST_HANDLER = 'Microsoft.ScreenSketch_8wekyb3d8bbwe!App'
$cases = @(
  @('setup', 'ask'), @('setup', 'working'), @('setup', 'done'), @('setup', 'notyet'), @('setup', 'fallback'),
  @('first', 'ask'), @('lost', 'ask'), @('lost', 'working'), @('lost', 'notyet'))
$sizes = @(@('', 540, 320), @('-min', 440, 320))
foreach ($lang in 'en-US', 'tr-TR') {
  foreach ($c in $cases) {
    $ctx, $state = $c
    $name = "handler-$ctx-$state-$lang"
    $env:GRAVESNIP_LANG = $lang
    $env:GRAVESNIP_TEST_HANDLER_STATE = $state
    $env:GRAVESNIP_INSTANCE = "setup-render-$PID"
    $env:GRAVESNIP_DATA_DIR = Join-Path $env:TEMP "gravesnip-setup-render-$PID\$name"
    New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
    $args1 = if ($ctx -eq 'setup') { '--setup-done' } else { "--handler-window $ctx" }
    $p = [HD]::Start($desk, $exe, $args1, (Split-Path $exe))
    Start-Sleep -Seconds 4
    foreach ($z in $sizes) {
      $r = [HD]::CaptureFrame($desk, 'gravesnip.window', $z[1], $z[2], "$out\$name$($z[0]).png")
      "$name$($z[0]) $r"
    }
    Stop-Process -Id $p -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
  }
}
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue (Join-Path $env:TEMP "gravesnip-setup-render-$PID")
