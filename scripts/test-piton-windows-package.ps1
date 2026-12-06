# Installation/uninstallation smoke test only. Never starts the GUI or engine service.
# Mutates installation registry/shortcuts: run only on a disposable GitHub-hosted VM.
[CmdletBinding()]
param([string]$Version = $env:PITON_VERSION)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $PSVersionTable.PSVersion.Major -lt 7) { throw 'Use PowerShell 7 on Windows' }
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Installation smoke tests require a disposable GitHub-hosted runner'
}
if (-not $env:RUNNER_TEMP -or -not (Test-Path -LiteralPath $env:RUNNER_TEMP -PathType Container)) {
    throw 'RUNNER_TEMP must exist'
}
$root = Split-Path $PSScriptRoot -Parent
if (-not $Version) {
    $manifest = Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw
    $section = [regex]::Match($manifest, '(?ms)^\[workspace\.package\]\r?\n(.*?)(?=^\[|\z)').Groups[1].Value
    $Version = [regex]::Match($section, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
}
if ($Version -notmatch '^\d+\.\d+\.\d+(?:-beta\.\d+)?$') { throw 'Invalid Piton version' }
$package = Join-Path $root 'target/piton/windows-package'
$setup = Join-Path $package "piton-$Version-windows-x64-setup.exe"
if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) { throw 'Build the Windows installer first' }
$uninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{3945E8D2-1AC0-48D3-B672-BAF1DBA36B25}_is1'

function Get-PitonInstallations {
    foreach ($hive in @([Microsoft.Win32.RegistryHive]::CurrentUser, [Microsoft.Win32.RegistryHive]::LocalMachine)) {
        foreach ($view in @([Microsoft.Win32.RegistryView]::Registry64, [Microsoft.Win32.RegistryView]::Registry32)) {
            $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, $view)
            try {
                $key = $base.OpenSubKey($uninstallKey)
                if ($key) {
                    try { [pscustomobject]@{ Location = [string]$key.GetValue('InstallLocation', '') } }
                    finally { $key.Dispose() }
                }
            } finally { $base.Dispose() }
        }
    }
}

function Assert-NoExistingInstallation {
    if (@(Get-PitonInstallations).Count -ne 0) { throw 'An existing Piton installer registration must not be replaced' }
    foreach ($scheme in @('Registry::HKEY_CURRENT_USER\Software\Classes\piton', 'Registry::HKEY_LOCAL_MACHINE\Software\Classes\piton')) {
        if (Test-Path -LiteralPath $scheme) { throw 'An existing Piton URL registration must not be replaced' }
    }
    foreach ($folder in @('Programs', 'DesktopDirectory')) {
        $shortcut = Join-Path ([Environment]::GetFolderPath($folder)) 'Piton.lnk'
        if (Test-Path -LiteralPath $shortcut) { throw 'An existing Piton shortcut must not be replaced' }
    }
}

function Invoke-FixtureProcess([string]$File, [string[]]$Arguments, [int]$TimeoutSeconds = 120) {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $File
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    # Every child is isolated from inherited app overrides; no credential or user-data probe.
    foreach ($name in @($info.Environment.Keys)) {
        if ($name -match '^(PITON_|ZERON_)') { [void]$info.Environment.Remove($name) }
    }
    $info.Environment['PITON_DATA_DIR'] = $data
    $info.Environment['LOCALAPPDATA'] = $local
    $process = [Diagnostics.Process]::Start($info)
    try {
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
            $process.Kill($true)
            [void]$process.WaitForExit(10000)
            throw 'Fixture child process timed out'
        }
        if ($process.ExitCode -ne 0) { throw "Fixture child failed with exit code $($process.ExitCode)" }
        return $stdout.GetAwaiter().GetResult().Trim()
    } finally { $process.Dispose() }
}

function Assert-OwnInstallation {
    $entries = @(Get-PitonInstallations)
    if ($entries.Count -eq 0) { throw 'The fixture installer did not register its installation' }
    foreach ($entry in $entries) {
        if (-not [string]::Equals($entry.Location.TrimEnd('\'), $install.TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Refusing to uninstall a registration outside this fixture'
        }
    }
}

function Remove-FixtureInstallation {
    $uninstaller = Join-Path $install 'unins000.exe'
    if (Test-Path -LiteralPath $uninstaller -PathType Leaf) {
        Assert-OwnInstallation
        [void](Invoke-FixtureProcess $uninstaller @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$(Join-Path $fixture 'uninstall.log')"))
        # Inno's final self-removal runs in a short-lived child after the main process exits.
        $deadline = [DateTime]::UtcNow.AddSeconds(15)
        while ((Test-Path -LiteralPath $install) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 100 }
    } elseif (@(Get-PitonInstallations).Count -eq 0 -and (Test-Path -LiteralPath $install)) {
        # A failed installer may have made files before creating its uninstaller.
        # This UUID-scoped fixture directory was absent before this script ran.
        Remove-Item -LiteralPath $install -Recurse -Force
    }
    if ((Test-Path -LiteralPath $install) -or @(Get-PitonInstallations).Count -ne 0) {
        throw 'Fixture uninstall did not remove its installation and registration'
    }
}

Assert-NoExistingInstallation
$fixture = Join-Path $env:RUNNER_TEMP "Piton 安装 smoke $([Guid]::NewGuid().ToString('N'))"
$install = Join-Path $fixture 'Piton 程序 files'
$data = Join-Path $fixture 'isolated data'
$local = Join-Path $fixture 'isolated local app data'
$defaultData = Join-Path $local 'Piton'
New-Item -ItemType Directory -Path $data, $defaultData -Force | Out-Null
$sentinels = @((Join-Path $data 'keep-after-uninstall.txt'), (Join-Path $defaultData 'keep-after-uninstall.txt'))
$marker = "Piton installation smoke fixture $([Guid]::NewGuid().ToString('N'))"
foreach ($sentinel in $sentinels) { [IO.File]::WriteAllText($sentinel, $marker) }
$result = [ordered]@{ version = $Version; scope = 'silent install, package contents, versions, uninstall, data retention; no GUI'; installed = $false; contents = $false; versions = $false; uninstalled = $false; dataRetained = $false; success = $false }
$failure = $null
try {
    # /VERYSILENT makes the installer's postinstall skipifsilent launch entry inactive.
    [void](Invoke-FixtureProcess $setup @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', "/DIR=$install", "/LOG=$(Join-Path $fixture 'install.log')"))
    Assert-OwnInstallation
    $result.installed = $true
    $app = Join-Path $install 'piton.exe'
    $files = Join-Path $install "beta/$Version"
    $helper = Join-Path $files 'engine/piton-engine.exe'
    foreach ($file in @($app, $helper, (Join-Path $files 'ui/app.luau'), (Join-Path $install 'vcruntime140.dll'), (Join-Path $install 'msvcp140.dll'), (Join-Path $files 'engine/vcruntime140.dll'), (Join-Path $files 'engine/msvcp140.dll'))) {
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw 'Installed package is missing an executable, UI, or CRT file' }
    }
    if (-not (Test-Path -LiteralPath (Join-Path $files 'plugins-builtin') -PathType Container)) { throw 'Installed plugins are missing' }
    $result.contents = $true
    if ((Invoke-FixtureProcess $app @('--version') 10) -ne "piton $Version") { throw 'Installed app version does not match' }
    if ((Invoke-FixtureProcess $helper @('--version') 10) -ne "piton-engine $Version") { throw 'Installed engine version does not match' }
    $result.versions = $true
} catch {
    $failure = $_
} finally {
    try {
        Remove-FixtureInstallation
        $result.uninstalled = $true
        Assert-NoExistingInstallation
        foreach ($sentinel in $sentinels) {
            if (-not (Test-Path -LiteralPath $sentinel -PathType Leaf) -or [IO.File]::ReadAllText($sentinel) -ne $marker) { throw 'Uninstall modified isolated user data' }
        }
        $result.dataRetained = $true
    } catch {
        if ($null -eq $failure) { $failure = $_ }
        else { Write-Warning 'Fixture cleanup also failed; inspect the runner-temp smoke logs' }
    }
    $result.success = $null -eq $failure
    $json = $result | ConvertTo-Json
    $json | Set-Content -LiteralPath (Join-Path $fixture 'result.json') -Encoding utf8NoBOM
    Write-Host $json
}
if ($null -ne $failure) { throw $failure }
Write-Host 'Windows silent install/uninstall smoke passed. GUI interaction was not tested.'
