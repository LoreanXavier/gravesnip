# Builds a release and writes the release files to dist/:
#   gravesnip-<ver>-x64-setup.exe     the exe; installs itself when started
#                                     without arguments (its name ends in -setup)
#   gravesnip-<ver>-x64-portable.zip  gravesnip.exe, resources.pri, portable.txt
#   SHA256SUMS                        sha256 of both, sha256sum format
#   winget/<ver>/                     the winget manifests with version, URL
#                                     and InstallerSha256 filled in
#
# Usage: pwsh scripts/package.ps1 [-NoBuild] [-OutDir <dir>]  (default: dist/;
# the folder is replaced)
# Honors CARGO_TARGET_DIR. Needs makepri (Windows SDK) for resources.pri.
param([switch]$NoBuild, [string]$OutDir)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo

$meta = cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
$pkg = $meta.packages | Where-Object name -eq 'gravesnip'
$ver = $pkg.version
$target = $meta.target_directory
Write-Host "gravesnip $ver, target dir $target"

if (-not $NoBuild) {
    cargo build --release -p gravesnip --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

$rel = Join-Path $target 'release'
$exe = Join-Path $rel 'gravesnip.exe'
$pri = Join-Path $rel 'resources.pri'
if (-not (Test-Path $exe)) { throw "missing $exe" }
# Without resources.pri the XAML windows cannot load, and the exe carries
# an empty copy for --install. Never ship that.
if (-not (Test-Path $pri) -or (Get-Item $pri).Length -eq 0) {
    throw "missing or empty $pri (is makepri.exe from the Windows SDK installed?)"
}

$dist = if ($OutDir) { [IO.Path]::GetFullPath($OutDir) } else { Join-Path $repo 'dist' }
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force $dist | Out-Null

$setupName = "gravesnip-$ver-x64-setup.exe"
$zipName = "gravesnip-$ver-x64-portable.zip"
$setup = Join-Path $dist $setupName
Copy-Item $exe $setup

$stage = Join-Path $dist 'portable'
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item $exe (Join-Path $stage 'gravesnip.exe')
Copy-Item $pri (Join-Path $stage 'resources.pri')
@"
gravesnip portable

This file turns on portable mode: settings and other app data are kept in
the data folder next to gravesnip.exe instead of %LOCALAPPDATA%\gravesnip.
Delete this file to use the normal location.

gravesnip still registers itself as the Win+Shift+S handler for your user
account when it starts. To undo that before deleting the folder, run:

    gravesnip.exe --unregister
"@ | Set-Content -Encoding utf8 (Join-Path $stage 'portable.txt')
$zip = Join-Path $dist $zipName
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
Remove-Item -Recurse -Force $stage

$sums = foreach ($f in @($setup, $zip)) {
    $h = (Get-FileHash -Algorithm SHA256 $f).Hash.ToLowerInvariant()
    "$h  $(Split-Path -Leaf $f)"
}
# LF line endings, as sha256sum writes them.
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS'), (($sums -join "`n") + "`n"))

# winget manifests for this version, from the templates in packaging/winget.
$setupHash = (Get-FileHash -Algorithm SHA256 $setup).Hash
$tmpl = Join-Path $repo 'packaging/winget/LoreanXavier.gravesnip/1.0.0'
$out = Join-Path $dist "winget/$ver"
New-Item -ItemType Directory -Force $out | Out-Null
foreach ($f in Get-ChildItem $tmpl -Filter '*.yaml') {
    $t = Get-Content -Raw $f.FullName
    $t = $t -replace 'PackageVersion: .*', "PackageVersion: $ver"
    $t = $t -replace 'download/v[^/]+/gravesnip-[^/]+-x64-setup\.exe', "download/v$ver/$setupName"
    $t = $t -replace 'releases/tag/v[0-9][^\s]*', "releases/tag/v$ver"
    $t = $t -replace 'InstallerSha256: .*', "InstallerSha256: $setupHash"
    # The template's note about the placeholder hash does not apply here.
    $t = $t -replace '(?m)^# (InstallerSha256 is a placeholder|manifests \(version).*\r?\n', ''
    [IO.File]::WriteAllText((Join-Path $out $f.Name), $t)
}

Write-Host ""
Get-ChildItem $dist -Recurse -File | ForEach-Object { "{0,10}  {1}" -f $_.Length, $_.FullName.Substring($dist.Length + 1) }
