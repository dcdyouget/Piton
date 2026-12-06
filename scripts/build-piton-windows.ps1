# Build only: no launch, installation, user-data access, signing or publication.
# Requires PowerShell 7, Rust MSVC x64, VS 2022 C++/Windows SDK and CMake.
[CmdletBinding()]
param([string]$Version = $env:PITON_VERSION)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $PSVersionTable.PSVersion.Major -lt 7) { throw 'Use PowerShell 7 on Windows' }
$root = Split-Path $PSScriptRoot -Parent
$manifest = Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw
$section = [regex]::Match($manifest, '(?ms)^\[workspace\.package\]\r?\n(.*?)(?=^\[|\z)').Groups[1].Value
$workspace = [regex]::Match($section, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $Version) { $Version = $workspace }
if ($Version -notmatch '^\d+\.\d+\.\d+(?:-beta\.\d+)?$' -or ($Version -split '-')[0] -ne $workspace) {
    throw 'Version must match the workspace version (optionally suffixed -beta.n)'
}
foreach ($tool in @('cargo', 'rustc', 'cmake')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is required" }
}
$target = 'x86_64-pc-windows-msvc'
$engineTarget = Join-Path $root 'target/piton/windows-engine'
$appTarget = Join-Path $root 'target/piton/windows-app'
$variables = @('LUAU_CXXFLAGS', 'PITON_ENGINE_VERSION', 'PITON_BETA_VERSION')
$previous = @{}
foreach ($name in $variables) { $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process') }
Push-Location $root
try {
    $env:LUAU_CXXFLAGS = '-DNDEBUG'
    $env:PITON_ENGINE_VERSION = $Version
    $env:PITON_BETA_VERSION = $Version
    & cargo build --release --locked --target $target --target-dir $engineTarget -p zeron --bin piton-engine
    if ($LASTEXITCODE -ne 0) { throw 'Piton Windows engine build failed' }
    Push-Location (Join-Path $root 'apps/zgx')
    try {
        & cargo build --release --locked --target $target --target-dir $appTarget --features beta --bin piton-zgx
        if ($LASTEXITCODE -ne 0) { throw 'Piton Windows desktop build failed' }
    } finally { Pop-Location }
    Write-Host "Built: $engineTarget/$target/release/piton-engine.exe"
    Write-Host "Built: $appTarget/$target/release/piton-zgx.exe"
} finally {
    Pop-Location
    foreach ($name in $variables) { [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process') }
}
