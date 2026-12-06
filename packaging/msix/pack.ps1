# Builds an unsigned ymux.msix for the Microsoft Store (the Store signs it).
# Usage: pwsh packaging/msix/pack.ps1 -Exe target/release/ymux.exe -Out dist/ymux.msix
param(
  [Parameter(Mandatory = $true)][string]$Exe,
  [Parameter(Mandatory = $true)][string]$Out
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Resolve-Path (Join-Path $here "../..")

# Version: Cargo's x.y.z becomes the 4-part x.y.z.0 MSIX needs.
$cargo = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"') { throw "No version in Cargo.toml" }
$version = "$($Matches[1]).$($Matches[2]).$($Matches[3]).0"

# Identity from Partner Center; placeholders until the app name is reserved.
$name = if ($env:MSIX_IDENTITY_NAME) { $env:MSIX_IDENTITY_NAME } else { "ErisLabs.YMUX" }
$publisher = if ($env:MSIX_PUBLISHER) { $env:MSIX_PUBLISHER } else { "CN=Eris Labs" }
$display = if ($env:MSIX_PUBLISHER_DISPLAY_NAME) { $env:MSIX_PUBLISHER_DISPLAY_NAME } else { "Eris Labs" }

$layout = Join-Path ([System.IO.Path]::GetTempPath()) ("ymux-msix-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $layout | Out-Null
Copy-Item $Exe (Join-Path $layout "ymux.exe")
Copy-Item (Join-Path $here "Assets") (Join-Path $layout "Assets") -Recurse
$esc = { param($s) [System.Security.SecurityElement]::Escape($s) }
(Get-Content (Join-Path $here "AppxManifest.xml") -Raw).
  Replace("{{IDENTITY_NAME}}", (& $esc $name)).
  Replace("{{PUBLISHER}}", (& $esc $publisher)).
  Replace("{{PUBLISHER_DISPLAY_NAME}}", (& $esc $display)).
  Replace("{{VERSION}}", $version) | Set-Content -Path (Join-Path $layout "AppxManifest.xml") -Encoding utf8

# makeappx ships with the Windows SDK on GitHub's Windows runners.
$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName -Descending | Select-Object -First 1
if (-not $makeappx) { throw "makeappx.exe not found (install the Windows SDK)" }
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Out) | Out-Null
& $makeappx.FullName pack /d $layout /p $Out /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed ($LASTEXITCODE)" }
Write-Host "Built $Out (version $version, identity $name, publisher $publisher)"
