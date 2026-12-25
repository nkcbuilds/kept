# Builds Kept in release mode and lays it out in dist\Kept:
#   kept.exe, Install Kept.cmd, extension\ (load unpacked, or submit the zip to a browser
#   store), plugins\ and README.md.
# Also makes dist\Kept-Setup.exe, the one-file installer people download: kept.exe carries the
# extension and plugins inside it and installs itself when it's named Kept-Setup.exe.
# Pass -Zip to also make dist\Kept-<version>-windows-x64.zip (the file Kept's updater looks for
# on a GitHub release), dist\Kept-extension-<version>.zip (for Edge Add-ons and Opera add-ons)
# and dist\Kept-extension-<version>-firefox.zip (for Firefox Add-ons).
param([switch]$Zip)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# cargo prints progress and warnings on stderr, which Windows PowerShell 5.1 would turn into
# terminating errors under 'Stop'; judge the build by its exit code instead.
$ErrorActionPreference = 'Continue'
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$ErrorActionPreference = 'Stop'

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
$out = Join-Path $PSScriptRoot 'dist\Kept'
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item (Join-Path $target 'release\kept.exe') $out
Copy-Item -Recurse 'extension' (Join-Path $out 'extension')
Copy-Item -Recurse 'plugins' (Join-Path $out 'plugins')
Copy-Item 'README.md' $out
if (Test-Path 'LICENSE') { Copy-Item 'LICENSE' $out }
Set-Content -Path (Join-Path $out 'Install Kept.cmd') -Encoding ascii -Value @'
@echo off
rem Installs Kept for this Windows account (no admin needed) and starts it.
"%~dp0kept.exe" install
'@
Copy-Item (Join-Path $target 'release\kept.exe') (Join-Path $PSScriptRoot 'dist\Kept-Setup.exe') -Force
Write-Host "Packaged into $out, and dist\Kept-Setup.exe"

if ($Zip) {
    $version = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
    $zipPath = Join-Path $PSScriptRoot "dist\Kept-$version-windows-x64.zip"
    if (Test-Path $zipPath) { Remove-Item $zipPath }
    Compress-Archive -Path $out -DestinationPath $zipPath
    Write-Host "Zipped to $zipPath"
    # kept.exe writes the store zips itself: Compress-Archive in Windows PowerShell puts
    # backslashes in the paths, which Firefox Add-ons rejects.
    & (Join-Path $out 'kept.exe') pack-extension (Join-Path $PSScriptRoot 'dist')
    if ($LASTEXITCODE -ne 0) { throw 'packing the extension failed' }
}
