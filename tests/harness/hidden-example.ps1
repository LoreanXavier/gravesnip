# usage: hidden-example.ps1 -Exe <snip-rs.exe> [-Args1 --settings] [-Out file.png]
param([string]$Exe, [string]$Args1 = '--settings', [string]$Out = 'tests/parity/out/hidden.png')
. "$PSScriptRoot/HiddenDesktop.ps1"
$exe = $Exe
$d = [HD]::Open('snip-rs-test'); "desktop $d"
$p = [HD]::Start('snip-rs-test', $exe, $Args1, (Split-Path $exe)); "pid $p"
Start-Sleep -Seconds 5
[HD]::List('snip-rs-test')
[HD]::Capture('snip-rs-test', 'snip-rs.window', 1116, 759, [IO.Path]::GetFullPath($Out))
Stop-Process -Id $p -Force
