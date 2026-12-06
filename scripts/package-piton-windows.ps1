# Produces a portable zip and per-user Inno Setup installer. Never installs or starts the UI.
[CmdletBinding()]
param([string]$Version = $env:PITON_VERSION, [switch]$SkipBuild)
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

function Find-InnoCompiler {
    $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    foreach ($base in @(${env:ProgramFiles(x86)}, $env:ProgramFiles, "$env:LOCALAPPDATA/Programs")) {
        if (-not $base) { continue }
        $path = Join-Path $base 'Inno Setup 6/ISCC.exe'
        if (Test-Path -LiteralPath $path -PathType Leaf) { return $path }
    }
    throw 'Inno Setup 6 is required (ISCC.exe)'
}

function Assert-PitonBinary([string]$Path, [string]$Identity) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 64 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) { throw 'Invalid PE executable' }
    $offset = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($offset -lt 0 -or $offset + 6 -gt $bytes.Length -or [BitConverter]::ToUInt32($bytes, $offset) -ne 0x4550 -or
        [BitConverter]::ToUInt16($bytes, $offset + 4) -ne 0x8664) { throw 'Piton package requires x64 PE executables' }
    $text = [Text.Encoding]::Latin1.GetString($bytes)
    if ($text -match 'https?://(staging\.|edge\.|api\.|releases\.)?zeron\.sh|github\.com/(repos/)?zeronsh/zeron/releases|client_01K[A-Z0-9]+|sh\.zeron\.app') {
        throw 'Upstream runtime identity or service endpoint found in Piton binary'
    }
    if ($text -match 'VM[\\/]src[\\/]l[a-z]+\.cpp|Luau was built with its asserts') { throw 'Luau assertions are enabled in a release binary' }
    $text = $null; $bytes = $null
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Path; $info.Arguments = '--version'
    $info.UseShellExecute = $false; $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true; $info.RedirectStandardError = $true
    # Version probes do not start the application or engine. Strip inherited app overrides.
    foreach ($name in @($info.Environment.Keys)) {
        if ($name -match '^(PITON_|ZERON_)') { [void]$info.Environment.Remove($name) }
    }
    $process = [Diagnostics.Process]::Start($info)
    try {
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(10000)) { $process.Kill($true); throw 'Version probe timed out' }
        if ($process.ExitCode -ne 0 -or $stdout.Result.Trim() -ne "$Identity $Version") { throw "Wrong $Identity version or identity" }
    } finally { $process.Dispose() }
}

function Copy-Tree([string]$From, [string]$To) {
    & robocopy $From $To /E /NFL /NDL /NJH /NJS /NP /XD .zgx /XF .lock .DS_Store | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "Resource copy failed ($LASTEXITCODE)" }
    $global:LASTEXITCODE = 0
}

function Find-CrtDirectory {
    # Ship the VS runtime beside each executable, including portable installations.
    $bases = @()
    if ($env:VCToolsRedistDir) { $bases += $env:VCToolsRedistDir }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
        $installation = (& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | Select-Object -First 1)
        if ($installation) {
            $redist = Join-Path $installation 'VC/Redist/MSVC'
            if (Test-Path -LiteralPath $redist) { $bases += @(Get-ChildItem -LiteralPath $redist -Directory | Sort-Object Name -Descending | ForEach-Object FullName) }
        }
    }
    foreach ($base in $bases) {
        $arch = Join-Path $base 'x64'
        if (-not (Test-Path -LiteralPath $arch)) { continue }
        foreach ($candidate in Get-ChildItem -LiteralPath $arch -Directory -Filter 'Microsoft.VC*.CRT') {
            if ((Test-Path (Join-Path $candidate.FullName 'vcruntime140.dll')) -and (Test-Path (Join-Path $candidate.FullName 'msvcp140.dll'))) { return $candidate.FullName }
        }
    }
    throw 'VS 2022 x64 redistributable CRT files are required for the portable package'
}

$iscc = Find-InnoCompiler
if (-not $SkipBuild) { & (Join-Path $PSScriptRoot 'build-piton-windows.ps1') -Version $Version }
$target = 'x86_64-pc-windows-msvc/release'
$app = Join-Path $root "target/piton/windows-app/$target/piton-zgx.exe"
$engine = Join-Path $root "target/piton/windows-engine/$target/piton-engine.exe"
Assert-PitonBinary $app 'piton'
Assert-PitonBinary $engine 'piton-engine'
$crt = Find-CrtDirectory
$out = Join-Path $root 'target/piton/windows-package'
$stem = "piton-$Version-windows-x64"
$stage = Join-Path $out $stem
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage -Force | Out-Null
Copy-Item -LiteralPath $app -Destination (Join-Path $stage 'piton.exe')
$files = Join-Path $stage "beta/$Version"
$helper = Join-Path $files 'engine'
New-Item -ItemType Directory -Path $helper -Force | Out-Null
Copy-Item -LiteralPath $engine -Destination (Join-Path $helper 'piton-engine.exe')
foreach ($destination in @($stage, $helper)) { Copy-Item -Path (Join-Path $crt '*.dll') -Destination $destination }
Copy-Tree (Join-Path $root 'apps/zgx/ui') (Join-Path $files 'ui')
if (Test-Path -LiteralPath (Join-Path $files 'ui/tests')) { Remove-Item -LiteralPath (Join-Path $files 'ui/tests') -Recurse -Force }
Copy-Tree (Join-Path $root 'apps/zgx/plugins-builtin') (Join-Path $files 'plugins-builtin')
foreach ($plugin in Get-ChildItem -LiteralPath (Join-Path $files 'plugins-builtin') -Directory) {
    Copy-Item -LiteralPath (Join-Path $root 'apps/zgx/plugins-sdk/zeron.luau') -Destination (Join-Path $plugin.FullName 'zeron.luau')
}
$licenses = Join-Path $stage 'licenses/fonts'
New-Item -ItemType Directory -Path $licenses -Force | Out-Null
foreach ($name in @('LICENSE', 'THIRD_PARTY_NOTICES.md')) { Copy-Item -LiteralPath (Join-Path $root $name) -Destination $stage }
Copy-Item -Path (Join-Path $root 'assets/fonts/licenses/*'), (Join-Path $root 'apps/zgx/fonts/*-OFL.txt') -Destination $licenses
Copy-Item -LiteralPath (Join-Path $root 'crates/voice/NOTICE.md') -Destination (Join-Path $stage 'licenses/speech-models.txt')
Copy-Item -LiteralPath (Join-Path $root 'dist/macos/About.txt') -Destination (Join-Path $stage 'About.txt')
# Used as a fallback for installed-version detection if the PE resource is unavailable.
[IO.File]::WriteAllText((Join-Path $stage 'piton-version'), $Version)
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath (Join-Path $out "$stem.zip") -Force
& $iscc /Qp "/DAppVersion=$Version" "/DFileVersion=$(($Version -split '-')[0])" "/DPackageDir=$stage" "/DOutputDir=$out" (Join-Path $root 'dist/windows/piton.iss')
if ($LASTEXITCODE -ne 0) { throw 'Piton installer build failed' }
$artifacts = @("$stem.zip", "$stem-setup.exe")
$checksums = foreach ($name in $artifacts) {
    $path = Join-Path $out $name
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing artifact: $name" }
    "$((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant())  $name"
}
$checksums | Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS.txt') -Encoding utf8NoBOM
Write-Host "Packaged: $out/$stem.zip and $out/$stem-setup.exe"
Write-Host 'Unsigned local artifacts; publish separately to the Piton release catalog.'
