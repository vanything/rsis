param(
    [string]$Target = ""
)

$ErrorActionPreference = "Stop"
$repo = Split-Path $PSScriptRoot -Parent
if (-not $Target) {
    $Target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo "target" }
}

Push-Location $repo
try {
    cargo build --release -p rsis-runtime -p rsis-uninstaller
    $assets = Join-Path $repo "apps\rsis-cli\assets"
    New-Item -ItemType Directory -Force -Path $assets | Out-Null
    Copy-Item (Join-Path $Target "release\rsis-runtime.exe") (Join-Path $assets "runtime-stub.exe") -Force
    Copy-Item (Join-Path $Target "release\rsis-uninstaller.exe") (Join-Path $assets "uninstaller-stub.exe") -Force
    Write-Host "Embedded stubs refreshed in $assets"
    Write-Host "Rebuild rsis: cargo build --release -p rsis-cli"
}
finally {
    Pop-Location
}
