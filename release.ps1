# Publishes a new Hotwire release on GitHub, which every Hotwire then installs by itself.
#
#   1. Raise `version` in Cargo.toml (e.g. 1.1.0 -> 1.2.0). Hotwire only updates to a higher version.
#   2. .\release.ps1 -Notes "What changed"
#
# Builds Hotwire.exe, commits and pushes, and creates the release vX.Y.Z with Hotwire.exe attached.
# Needs the GitHub CLI signed in (gh auth login).
param([string]$Notes = '')
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')

$version = ((Get-Content (Join-Path $here 'Cargo.toml')) | Select-String '^version = "(.+)"').Matches[0].Groups[1].Value
$tag = "v$version"
$repo = 'Videoscheat13/Hotwire'

$ErrorActionPreference = 'Continue'
gh release view $tag --repo $repo *> $null
$exists = ($LASTEXITCODE -eq 0)
$ErrorActionPreference = 'Stop'
if ($exists) { throw "$tag is already released. Raise the version in Cargo.toml first." }

& (Join-Path $here 'build.ps1')
$exe = Join-Path $here 'dist\Hotwire.exe'

Push-Location $here
try {
    $ErrorActionPreference = 'Continue'
    git add -A
    git commit -q -m "Hotwire $tag" 2>&1 | Out-Null
    git push -q 2>&1 | Out-Null
    if (-not $Notes) { $Notes = "Hotwire $tag" }
    gh release create $tag $exe --repo $repo --title "Hotwire $tag" --notes $Notes
    if ($LASTEXITCODE -ne 0) { throw 'gh release create failed' }
} finally { Pop-Location }
Write-Host "Released $tag"
