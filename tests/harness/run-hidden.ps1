# Runs a command line on a hidden desktop and waits for it, with its output
# in a log file. Everything it starts (cargo test, the gravesnip processes
# the tests launch, their console windows) inherits that desktop, so
# nothing appears on the user's screen and no input reaches it.
# usage: run-hidden.ps1 -Command 'cargo test --workspace --locked' -Log out.log
#        [-Desk gravesnip-tests] [-Cwd <dir>] [-TimeoutSec 1800]
# Exit code: the command's.
param([Parameter(Mandatory)][string]$Command, [Parameter(Mandatory)][string]$Log,
      [string]$Desk = 'gravesnip-tests', [string]$Cwd = (Get-Location).Path, [int]$TimeoutSec = 1800)
. "$PSScriptRoot/HiddenDesktop.ps1"
$log = [IO.Path]::GetFullPath($Log)
New-Item -ItemType Directory -Force (Split-Path $log) | Out-Null
$exitFile = "$log.exit"
Remove-Item -Force -ErrorAction SilentlyContinue $log, $exitFile
$cmd = Join-Path $env:SystemRoot 'System32\cmd.exe'
# cmd /s /c "<command> > log 2>&1 & echo %errorlevel% > log.exit"
$line = "/d /s /c `"$Command > `"$log`" 2>&1 & call echo %^errorlevel% > `"$exitFile`"`""
[HD]::Open($Desk) | Out-Null
$p = [HD]::Start($Desk, $cmd, $line, $Cwd)
if ($p -le 0) { throw "could not start on desktop $Desk (error $(-$p))" }
$proc = Get-Process -Id $p -ErrorAction SilentlyContinue
if ($proc -and -not $proc.WaitForExit($TimeoutSec * 1000)) {
  Stop-Process -Id $p -Force -ErrorAction SilentlyContinue
  throw "timed out after $TimeoutSec s"
}
$code = if (Test-Path $exitFile) { [int]((Get-Content $exitFile -Raw).Trim()) } else { -1 }
Remove-Item -Force -ErrorAction SilentlyContinue $exitFile
exit $code
