# Builds Kept in release mode and lays it out in dist\Kept:
#   kept.exe, extension\ (load unpacked in Chrome or Edge) and README.md.
# Pass -Zip to also make dist\Kept-<version>-windows.zip.
param([switch]$Zip)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# cargo prints progress and warnings on stderr, which Windows PowerShell 5.1 would turn into
# terminating errors under 'Stop'; judge the build by its exit code instead.
$ErrorActionPreference = 'Continue'
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$ErrorActionPreference = 'Stop'

$out = Join-Path $PSScriptRoot 'dist\Kept'
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item 'target\release\kept.exe' $out
Copy-Item -Recurse 'extension' (Join-Path $out 'extension')
Copy-Item 'README.md' $out
Write-Host "Packaged into $out"

if ($Zip) {
    $version = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
    $zipPath = Join-Path $PSScriptRoot "dist\Kept-$version-windows.zip"
    if (Test-Path $zipPath) { Remove-Item $zipPath }
    Compress-Archive -Path $out -DestinationPath $zipPath
    Write-Host "Zipped to $zipPath"
}
