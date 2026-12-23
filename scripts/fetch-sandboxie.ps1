<#
.SYNOPSIS
  Downloads the official Sandboxie Classic installer pinned in scripts/sandboxie.json
  and verifies its SHA-256 checksum. Used by the release pipeline and the sandbox
  workflows: on GitHub Actions, the next steps find the installer in $env:SANDBOXIE_SETUP.
.PARAMETER Destination
  Folder that receives the installer and a copy of the pin file.
#>
param(
    [Parameter(Mandatory = $true)]
    [string] $Destination
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$pinFile = Join-Path $PSScriptRoot 'sandboxie.json'
$pin = Get-Content -Raw -Path $pinFile | ConvertFrom-Json

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$target = Join-Path $Destination $pin.fileName

Write-Host "Downloading Sandboxie Classic $($pin.version) from $($pin.url)"
Invoke-WebRequest -Uri $pin.url -OutFile $target -UseBasicParsing

$actual = (Get-FileHash -Algorithm SHA256 -Path $target).Hash.ToLowerInvariant()
$expected = $pin.sha256.ToLowerInvariant()
if ($actual -ne $expected) {
    Remove-Item -Force $target
    throw "Checksum mismatch for $($pin.fileName): expected $expected, got $actual"
}

Copy-Item -Path $pinFile -Destination (Join-Path $Destination 'sandboxie.json') -Force
if ($env:GITHUB_ENV) { "SANDBOXIE_SETUP=$target" | Add-Content -Path $env:GITHUB_ENV }
Write-Host "Sandboxie Classic $($pin.version) verified (SHA-256 $actual)"
