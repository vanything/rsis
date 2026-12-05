$ErrorActionPreference = "Stop"
$source = Join-Path $PSScriptRoot "src\main.rs"
$output = Join-Path $PSScriptRoot "dist\MyApp.exe"
$pdb = Join-Path $PSScriptRoot "dist\MyApp.pdb"

New-Item -ItemType Directory -Force -Path (Split-Path $output -Parent) | Out-Null
rustc --edition 2021 -O -C debuginfo=0 $source -o $output
Remove-Item $pdb -Force -ErrorAction SilentlyContinue
Write-Host "Built $output"
