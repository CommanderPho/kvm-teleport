# Build mousehop-windows-x86_64.msi from the staged Windows release folder.
#
# Prereqs:
#   1. Staged payload from scripts/build-windows-release.ps1
#        (or set $env:MOUSEHOP_WINDOWS_STAGE)
#   2. WiX Toolset v5 on PATH:
#        dotnet tool install --global wix --version 5.0.2
#        wix extension add -g WixToolset.UI.wixext/5.0.2
#
# Output:
#   target/release/mousehop-windows-x86_64.msi
#
# Override output with $env:MOUSEHOP_MSI_OUT.
#
# Run from the repo root:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package-windows-msi.ps1

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$stage = if ($env:MOUSEHOP_WINDOWS_STAGE) {
    $env:MOUSEHOP_WINDOWS_STAGE
} else {
    Join-Path $root "target\release\mousehop-windows"
}
$stageExe = Join-Path $stage "mousehop.exe"
$wxs = Join-Path $root "packaging\windows\Mousehop.wxs"
$iconDir = Join-Path $root "assets\icons\ico"
$iconFile = Join-Path $iconDir "mousehop-DEV.ico"
$outMsi = if ($env:MOUSEHOP_MSI_OUT) {
    $env:MOUSEHOP_MSI_OUT
} else {
    Join-Path $root "target\release\mousehop-windows-x86_64.msi"
}

if (-not (Test-Path -LiteralPath $wxs)) {
    Write-Error "Missing WiX source: $wxs"
}
if (-not (Test-Path -LiteralPath $stageExe)) {
    Write-Error @"
Missing staged release: $stageExe

Build it first:
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-windows-release.ps1
"@
}
if (-not (Test-Path -LiteralPath $iconFile)) {
    Write-Error "Missing installer icon: $iconFile"
}

$wixCmd = Get-Command wix -ErrorAction SilentlyContinue
if (-not $wixCmd) {
    Write-Error @"
WiX Toolset v5 (`wix`) not found on PATH.

Install:
  dotnet tool install --global wix --version 5.0.2
  wix extension add -g WixToolset.UI.wixext/5.0.2
"@
}

$wixVersionOutput = & wix --version 2>&1 | Out-String
if ($wixVersionOutput -notmatch '(?m)^5\.') {
    Write-Error @"
WiX Toolset v5 is required (Files harvest). Found:
$wixVersionOutput

Upgrade:
  dotnet tool update --global wix --version 5.0.2
  wix extension add -g WixToolset.UI.wixext/5.0.2
"@
}

# Read [workspace.package] version from the root Cargo.toml.
$cargoToml = Get-Content -LiteralPath (Join-Path $root "Cargo.toml") -Raw
if ($cargoToml -notmatch '(?ms)\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"') {
    Write-Error "Could not parse [workspace.package] version from Cargo.toml"
}
$productVersion = $Matches[1]
# MSI ProductVersion allows at most three numeric fields (Major.Minor.Build).
if ($productVersion -match '^(\d+)\.(\d+)\.(\d+)') {
    $msiVersion = "$($Matches[1]).$($Matches[2]).$($Matches[3])"
} else {
    Write-Error "Unsupported Cargo version for MSI ProductVersion: $productVersion"
}

$outDir = Split-Path -Parent $outMsi
if ($outDir -and -not (Test-Path -LiteralPath $outDir)) {
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
}

$stageFull = [System.IO.Path]::GetFullPath($stage)
$iconDirFull = [System.IO.Path]::GetFullPath($iconDir)
$outMsiFull = [System.IO.Path]::GetFullPath($outMsi)

Write-Host "==> stage: $stageFull"
Write-Host "==> version: $msiVersion (from Cargo.toml $productVersion)"
Write-Host "==> icon: $iconFile"
Write-Host "==> wix build -> $outMsiFull"

& wix build `
    -arch x64 `
    -ext WixToolset.UI.wixext `
    -b "Stage=$stageFull" `
    -b "Icon=$iconDirFull" `
    -d "ProductVersion=$msiVersion" `
    $wxs `
    -o $outMsiFull
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

if (-not (Test-Path -LiteralPath $outMsiFull)) {
    Write-Error "WiX build reported success but MSI missing: $outMsiFull"
}

$sizeMb = [math]::Round((Get-Item -LiteralPath $outMsiFull).Length / 1MB, 1)
Write-Host "==> done: $outMsiFull ($sizeMb MB)"
