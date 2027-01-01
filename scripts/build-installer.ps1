# Builds the admin scan helper, then the Space Saver installer.
#
# Usage (from any folder):
#   powershell -ExecutionPolicy Bypass -File "<repo>\scripts\build-installer.ps1"
#
# Needs Rust and Node.js, and `npm ci` run once in the ui folder.
# Stops at the first error. Prints the installer's path, size, and SHA-256.

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'target'
$helper = Join-Path $target 'release\space-saver-helper.exe'
$tauriCli = Join-Path $root 'ui\node_modules\.bin\tauri.cmd'
$bundleDir = Join-Path $target 'release\bundle\nsis'

function Assert-Success($label) {
    if ($LASTEXITCODE -ne 0) {
        throw "$label failed with exit code $LASTEXITCODE."
    }
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'cargo was not found. Install Rust first.'
}
if (-not (Test-Path $tauriCli)) {
    throw "The Tauri CLI was not found at $tauriCli. Run 'npm ci' in the ui folder first."
}

# The release config refers to ..\target, so the build must use that folder.
Push-Location $root
try {
    $metadataLines = & cargo metadata --format-version 1 --no-deps
    Assert-Success 'cargo metadata'
    $targetDirectory = ($metadataLines -join "`n" | ConvertFrom-Json).target_directory
    if ([IO.Path]::GetFullPath($targetDirectory).TrimEnd('\') -ne [IO.Path]::GetFullPath($target).TrimEnd('\')) {
        throw "Cargo builds into $targetDirectory, but this script expects $target. Unset CARGO_TARGET_DIR and try again."
    }

    Write-Host 'Building space-saver-helper.exe (release)...'
    & cargo build --release -p scanner --bin space-saver-helper
    Assert-Success 'Building space-saver-helper.exe'
    if (-not (Test-Path $helper)) {
        throw "The helper was not found at $helper after the build."
    }
}
finally {
    Pop-Location
}

$startedAt = Get-Date

Write-Host 'Building the installer (Tauri, release config)...'
Push-Location (Join-Path $root 'src-tauri')
try {
    & $tauriCli build --config tauri.release.conf.json
    Assert-Success 'The Tauri build'
}
finally {
    Pop-Location
}

$installer = Get-ChildItem -Path $bundleDir -Filter '*-setup.exe' -File -ErrorAction SilentlyContinue |
    Where-Object { $_.LastWriteTime -ge $startedAt } |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $installer) {
    throw "No new installer was found in $bundleDir."
}

$sizeMb = [math]::Round($installer.Length / 1MB, 1)
$hash = (Get-FileHash -Algorithm SHA256 -Path $installer.FullName).Hash

Write-Host ''
Write-Host 'Installer built.'
Write-Host "Path:   $($installer.FullName)"
Write-Host "Size:   $sizeMb MB ($($installer.Length) bytes)"
Write-Host "SHA-256: $hash"
