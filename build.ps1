# Builds Hotwire.exe (release) into dist\Hotwire.exe, and also copies it to -Out if given:
#   .\build.ps1 -Out "D:\Games\Hotwire.exe"
#
# Needs Rust (rustup, x86_64-pc-windows-gnu) and MinGW-w64 for dlltool/as:
#   winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e
param([switch]$Debug, [string]$Out = '')
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

# Put MinGW's bin first, so rustc finds its dlltool (and dlltool finds as).
$mingw = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Directory -Filter 'BrechtSanders.WinLibs*' -ErrorAction SilentlyContinue |
    ForEach-Object { Join-Path $_.FullName 'mingw64\bin' } | Where-Object { Test-Path (Join-Path $_ 'dlltool.exe') } | Select-Object -First 1
if (-not $mingw) {
    $dt = Get-Command dlltool.exe -ErrorAction SilentlyContinue
    if ($dt) { $mingw = Split-Path $dt.Source }
}
if (-not $mingw) { throw 'MinGW-w64 not found. Install it: winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e' }
$env:Path = "$mingw;$env:Path"

# Keep your user folder (and so your Windows name) out of the exe.
$env:RUSTFLAGS = "$env:RUSTFLAGS --remap-path-prefix=$env:USERPROFILE=~".Trim()

Push-Location $here
try {
    # cargo writes its progress to stderr; Windows PowerShell would treat that as an error.
    $ErrorActionPreference = 'Continue'
    if ($Debug) { cargo build } else { cargo build --release }
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally { Pop-Location }

$profile_ = if ($Debug) { 'debug' } else { 'release' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $here 'target' }
$exe = Join-Path $target "$profile_\hotwire.exe"
$dist = Join-Path $here 'dist\Hotwire.exe'
New-Item -ItemType Directory -Force (Split-Path $dist) | Out-Null
Copy-Item $exe $dist -Force
Write-Host "Built $dist"
if ($Out) {
    Copy-Item $exe $Out -Force
    Write-Host "Copied to $Out"
}
