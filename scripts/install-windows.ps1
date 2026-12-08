# Copy the built mousehop.exe into %USERPROFILE%\bin and add a Start Menu shortcut.
#
# Installs only the single executable:
#   target\release\mousehop-windows\mousehop.exe  ->  %USERPROFILE%\bin\mousehop.exe
# then creates
#   %APPDATA%\Microsoft\Windows\Start Menu\Programs\Mousehop.lnk
#
# GTK DLLs are not copied into ~/bin. They must already be on PATH (the gvsbuild
# prefix from the README Windows §3 env setup: C:\gtk-build\gtk\x64\release\bin).
# The portable zip still ships DLLs beside the exe for machines without that stack.
#
# Prereq: run scripts/build-windows-release.ps1 first (or the "Build mousehop.exe
# (release)" workspace task). Override the stage dir with $env:MOUSEHOP_WINDOWS_STAGE
# if needed.
#
# Run from the repo root:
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
$destBin = Join-Path $env:USERPROFILE "bin"
$destExe = Join-Path $destBin "mousehop.exe"
$startMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$shortcutPath = Join-Path $startMenuDir "Mousehop.lnk"

if (-not (Test-Path -LiteralPath $stageExe)) {
    Write-Error @"
Missing staged release: $stageExe

Build it first:
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-windows-release.ps1
"@
}

function Stop-MousehopAtPath {
    param([string]$ExePath)
    if (-not $ExePath) { return }
    $full = [System.IO.Path]::GetFullPath($ExePath)
    $locked = Get-CimInstance Win32_Process -Filter "Name = 'mousehop.exe'" -ErrorAction SilentlyContinue |
        Where-Object {
            if (-not $_.ExecutablePath) { return $false }
            $path = [System.IO.Path]::GetFullPath($_.ExecutablePath)
            $path.Equals($full, [System.StringComparison]::OrdinalIgnoreCase)
        }
    if (-not $locked) { return }
    $pids = @($locked | ForEach-Object { $_.ProcessId })
    Write-Host "==> stopping $($pids.Count) mousehop process(es) locking install target: $($pids -join ', ')"
    foreach ($proc in $locked) {
        Stop-Process -Id $proc.ProcessId -Force -ErrorAction Stop
    }
    Start-Sleep -Milliseconds 800
}

New-Item -ItemType Directory -Force -Path $destBin | Out-Null
New-Item -ItemType Directory -Force -Path $startMenuDir | Out-Null

Stop-MousehopAtPath -ExePath $destExe

Write-Host "==> stage: $stageExe"
Write-Host "==> install: $destExe"
Copy-Item -LiteralPath $stageExe -Destination $destExe -Force

if (-not (Test-Path -LiteralPath $destExe)) {
    Write-Error "Install failed: expected $destExe after copy."
}

Write-Host "==> Start Menu shortcut: $shortcutPath"
$wsh = New-Object -ComObject WScript.Shell
$shortcut = $wsh.CreateShortcut($shortcutPath)
$shortcut.TargetPath = $destExe
$shortcut.WorkingDirectory = $destBin
$shortcut.WindowStyle = 1
$shortcut.Description = "Mousehop"
$shortcut.IconLocation = "$destExe,0"
$shortcut.Save()
[System.Runtime.Interopservices.Marshal]::ReleaseComObject($wsh) | Out-Null

Write-Host "==> done: $destExe"
Write-Host "==> Start Menu: Mousehop"
if ($env:Path -notlike "*gtk-build*" -and $env:Path -notlike "*\gtk\x64\release\bin*") {
    Write-Host "==> tip: GTK DLLs must be on PATH (e.g. C:\gtk-build\gtk\x64\release\bin) for this single-exe install to launch"
}
if ($env:Path -notlike "*$destBin*") {
    Write-Host "==> tip: add $destBin to your user PATH to run mousehop.exe from a terminal"
}
