# Build (if needed) and install the Mousehop Windows MSI.
#
# Installs the full staged payload (exe + GTK DLLs + SVG loader) into
#   C:\Program Files\Mousehop\
# and adds a Start Menu shortcut. Requires elevation (per-machine MSI).
#
# Steps:
#   1. Ensure target\release\mousehop-windows\ exists
#      (runs scripts\build-windows-release.ps1 when missing, unless
#       $env:MOUSEHOP_WINDOWS_STAGE is set)
#   2. Build the MSI via scripts\package-windows-msi.ps1
#   3. msiexec /i … (quiet by default; set $env:MOUSEHOP_MSI_UI=1 for UI)
#
# Override MSI path with $env:MOUSEHOP_MSI_OUT after packaging.
#
# Run from an elevated PowerShell (or accept the UAC prompt from msiexec):
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/install-windows.ps1

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$stage = if ($env:MOUSEHOP_WINDOWS_STAGE) {
    $env:MOUSEHOP_WINDOWS_STAGE
} else {
    Join-Path $root "target\release\mousehop-windows"
}
$stageExe = Join-Path $stage "mousehop.exe"
$packageScript = Join-Path $root "scripts\package-windows-msi.ps1"
$msi = if ($env:MOUSEHOP_MSI_OUT) {
    $env:MOUSEHOP_MSI_OUT
} else {
    Join-Path $root "target\release\mousehop-windows-x86_64.msi"
}
$installExe = Join-Path ${env:ProgramFiles} "Mousehop\mousehop.exe"

if (-not (Test-Path -LiteralPath $packageScript)) {
    Write-Error "Missing packaging script: $packageScript"
}

if (-not (Test-Path -LiteralPath $stageExe)) {
    if ($env:MOUSEHOP_WINDOWS_STAGE) {
        Write-Error "Missing staged release: $stageExe (MOUSEHOP_WINDOWS_STAGE is set)"
    }
    Write-Host "==> stage missing; running build-windows-release.ps1"
    $buildScript = Join-Path $root "scripts\build-windows-release.ps1"
    & $buildScript
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
    if (-not (Test-Path -LiteralPath $stageExe)) {
        Write-Error "Build finished but stage still missing: $stageExe"
    }
}

Write-Host "==> packaging MSI"
& $packageScript
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

if (-not (Test-Path -LiteralPath $msi)) {
    Write-Error "Expected MSI missing after package: $msi"
}

# Stop a previous install so msiexec can replace files.
$installFull = [System.IO.Path]::GetFullPath($installExe)
$locked = Get-CimInstance Win32_Process -Filter "Name = 'mousehop.exe'" -ErrorAction SilentlyContinue |
    Where-Object {
        if (-not $_.ExecutablePath) { return $false }
        $path = [System.IO.Path]::GetFullPath($_.ExecutablePath)
        $path.Equals($installFull, [System.StringComparison]::OrdinalIgnoreCase)
    }
if ($locked) {
    $pids = @($locked | ForEach-Object { $_.ProcessId })
    Write-Host "==> stopping $($pids.Count) installed mousehop process(es): $($pids -join ', ')"
    foreach ($proc in $locked) {
        Stop-Process -Id $proc.ProcessId -Force -ErrorAction Stop
    }
    Start-Sleep -Milliseconds 800
}

$msiFull = [System.IO.Path]::GetFullPath($msi)
$ui = $env:MOUSEHOP_MSI_UI -eq "1"
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).
    IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

$msiArgs = @("/i", "`"$msiFull`"")
if (-not $ui) {
    $msiArgs += "/qn"
}
$msiArgs += "/norestart"

Write-Host "==> msiexec /i `"$msiFull`" $(if ($ui) { '(UI)' } else { '/qn' })$(if (-not $isAdmin) { ' (elevating)' })"
$startParams = @{
    FilePath     = "msiexec.exe"
    ArgumentList = $msiArgs
    Wait         = $true
    PassThru     = $true
}
if (-not $isAdmin) {
    # Per-machine MSI needs admin; trigger UAC rather than a silent no-op.
    $startParams.Verb = "RunAs"
}
try {
    $proc = Start-Process @startParams
} catch {
    Write-Error "msiexec elevation was cancelled or failed: $($_.Exception.Message)"
}
if ($proc.ExitCode -ne 0) {
    Write-Error "msiexec failed with exit code $($proc.ExitCode). Set MOUSEHOP_MSI_UI=1 for the installer UI."
}

if (-not (Test-Path -LiteralPath $installExe)) {
    Write-Error "Install finished but exe missing: $installExe"
}

Write-Host "==> done: $installExe"
Write-Host "==> Start Menu: Mousehop"
Write-Host "==> uninstall: Settings → Apps → Mousehop, or msiexec /x `"$msiFull`""
