# Package the agent, web client, and license files into a zip archive.
#
# Usage: scripts/package.ps1 -Binary <path> -Target <triple> -OutputDir <dir>
param(
    [Parameter(Mandatory = $true)][string]$Binary,
    [Parameter(Mandatory = $true)][string]$Target,
    [Parameter(Mandatory = $true)][string]$OutputDir
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot

if (-not (Test-Path $Binary)) {
    throw "binary not found: $Binary"
}

if (-not (Test-Path (Join-Path $repoRoot "web/dist/index.html"))) {
    throw "web/dist/index.html is missing; run the web build first"
}

$stage = Join-Path ([System.IO.Path]::GetTempPath()) ("osib-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Path $stage | Out-Null

try {
    Copy-Item $Binary (Join-Path $stage "osib-agent.exe")
    Copy-Item (Join-Path $repoRoot "web/dist") (Join-Path $stage "web") -Recurse
    Copy-Item (Join-Path $repoRoot "README.md") $stage
    Copy-Item (Join-Path $repoRoot "LICENSE-MIT") $stage
    Copy-Item (Join-Path $repoRoot "LICENSE-APACHE") $stage

    New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
    $archive = Join-Path $OutputDir "osib-agent-$Target.zip"
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $archive -Force
    Write-Host "wrote $archive"
}
finally {
    Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
}
