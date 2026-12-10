# Runs a test resident of gravesnip on the hidden desktop with a fixed frozen
# frame, drives the overlay with posted mouse/key messages, and saves
# PrintWindow captures plus the capture animation frames. Never touches the
# visible desktop, the clipboard, the screenshots folder or notifications.
# usage: hidden-snip.ps1 -Exe <gravesnip.exe> -Frame <png> -Out <dir>
#        [-Uri ms-screenclip:///?source=HotKey] [-Script "down,400,300;move,800,600;dump,1;up,800,600"]
# -Tips keeps first-use teaching tips (off by default).
# Steps: down/move/hover/up,x,y (client px) | vdown/vmove/vhover/vup,x,y (virtual px) | key,vk | keyup,vk | type,text (WM_CHAR) | msg,id (posts message id, wParam/lParam 0) | refind (new overlay window after a reopen) | dump,n (offscreen render
# of the overlay to state-n-<monitor>.png) | grab,name (PrintWindow) | wait,ms
param([string]$Exe, [string]$Frame, [string]$Out, [string]$Uri = 'ms-screenclip:///?source=HotKey',
      [string]$Script = 'grab,idle;down,400,300;move,600,450;move,800,600;grab,drag;up,800,600;wait,600', [switch]$Tips)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../harness/HiddenDesktop.ps1"
$desk = 'gravesnip-test'
New-Item -ItemType Directory -Force $Out | Out-Null
$env:GRAVESNIP_INSTANCE = 'hidden-test'
# Own data folder (settings, overlay prefs, metrics, temp files), so the
# user's %LOCALAPPDATA%\gravesnip is never read or written. A caller may set it.
if (-not $env:GRAVESNIP_DATA_DIR) { $env:GRAVESNIP_DATA_DIR = Join-Path $env:TEMP 'gravesnip-hidden\gravesnip' }
New-Item -ItemType Directory -Force $env:GRAVESNIP_DATA_DIR | Out-Null
$env:GRAVESNIP_TEST_FRAME = (Resolve-Path $Frame).Path
$env:GRAVESNIP_TEST_QUIET = '1'
# First-use teaching tips cover part of the screen; -Tips keeps them.
if ($Tips) { Remove-Item Env:GRAVESNIP_NO_TIPS -ErrorAction SilentlyContinue } else { $env:GRAVESNIP_NO_TIPS = '1' }
$env:GRAVESNIP_TEST_DUMP = (Resolve-Path $Out).Path
[void][HD]::Open($desk)
$p = [HD]::Start($desk, $Exe, $Uri, (Split-Path $Exe))
"pid $p"
function Get-Overlay { foreach ($l in [HD]::List($desk)) { $f = $l.Split("`t"); if ($f[1] -eq "$p" -and $f[2] -eq 'gravesnip.overlay') { return [IntPtr][long]$f[0] } }; return [IntPtr]::Zero }
$h = [IntPtr]::Zero
for ($i = 0; $i -lt 100 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 100; $h = Get-Overlay }
if ($h -eq [IntPtr]::Zero) { 'overlay not found'; Stop-Process -Id $p -Force; exit 1 }
"overlay $h"
Start-Sleep -Milliseconds 500
function Get-LParam($x, $y) { [IntPtr](([int]$y -shl 16) -bor ([int]$x -band 0xFFFF)) }
foreach ($s in $Script.Split(';')) {
  $a = $s.Split(',')
  switch ($a[0]) {
    'down'  { [void][HD]::PostMessage($h, 0x201, [IntPtr]1, (Get-LParam $a[1] $a[2])); Start-Sleep -Milliseconds 50 }
    'move'  { [void][HD]::PostMessage($h, 0x200, [IntPtr]1, (Get-LParam $a[1] $a[2])); Start-Sleep -Milliseconds 50 }
    'hover' { [void][HD]::PostMessage($h, 0x200, [IntPtr]0, (Get-LParam $a[1] $a[2])); Start-Sleep -Milliseconds 50 }
    'up'    { [void][HD]::PostMessage($h, 0x202, [IntPtr]0, (Get-LParam $a[1] $a[2])); Start-Sleep -Milliseconds 50 }
    # v-steps take virtual-desktop px: posted to the first overlay window,
    # offset by its origin (the overlay maps client px through the window rect).
    { $_ -in 'vdown','vmove','vhover','vup' } {
      $r = [HD]::WinRect($h); $m = @{ vdown = 0x201; vmove = 0x200; vhover = 0x200; vup = 0x202 }[$a[0]]
      $wp = if ($a[0] -in 'vdown','vmove') { 1 } else { 0 }
      [void][HD]::PostMessage($h, $m, [IntPtr]$wp, (Get-LParam ([int]$a[1] - $r[0]) ([int]$a[2] - $r[1]))); Start-Sleep -Milliseconds 50 }
    'key'   { [void][HD]::PostMessage($h, 0x100, [IntPtr][int]$a[1], [IntPtr]0); Start-Sleep -Milliseconds 50 }
    'keyup' { [void][HD]::PostMessage($h, 0x101, [IntPtr][int]$a[1], [IntPtr]0); Start-Sleep -Milliseconds 50 }
    'type'  { foreach ($ch in $a[1].ToCharArray()) { [void][HD]::PostMessage($h, 0x102, [IntPtr][int]$ch, [IntPtr]0); Start-Sleep -Milliseconds 20 } }
    'dump'  { [void][HD]::PostMessage($h, 0x804D, [IntPtr][int]$a[1], [IntPtr]0); Start-Sleep -Milliseconds 1500 }
    'msg'   { "msg $($a[1]): $([HD]::PostChecked($h, [uint32][int]$a[1]))"; Start-Sleep -Milliseconds 50 }
    # After the overlay closed and opened again: wait for the new window.
    'refind' { $old = $h; $h = [IntPtr]::Zero; for ($i = 0; $i -lt 100 -and ($h -eq [IntPtr]::Zero -or $h -eq $old); $i++) { Start-Sleep -Milliseconds 50; $h = Get-Overlay }; "refind $old -> $h" }
    'wait'  { Start-Sleep -Milliseconds ([int]$a[1]) }
    'grab'  { Start-Sleep -Milliseconds 150; [HD]::Capture($desk, 'gravesnip.overlay', 0, 0, (Join-Path (Resolve-Path $Out).Path "$($a[1]).png")) }
  }
}
"windows left:"; [HD]::List($desk) | Where-Object { $_ -match "`t$p`t" }
Stop-Process -Id $p -Force -ErrorAction SilentlyContinue
Get-ChildItem $Out | Select-Object Name, Length | Format-Table -AutoSize | Out-String
