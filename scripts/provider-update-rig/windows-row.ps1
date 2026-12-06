param(
  [Parameter(Mandatory)] [ValidateSet("before","after")] [string] $Label,
  [Parameter(Mandatory)] [string] $Row,
  [Parameter(Mandatory)] [string] $Target,
  [Parameter(Mandatory)] [string] $Launcher,
  [int] $Port = 27911,
  [int] $Seconds = 3,
  [string[]] $ExtraPath = @(),
  [string] $BeforeExe = ""
)
$ErrorActionPreference = "Stop"
$rig = "$env:TEMP\piton-provider-checks"
$repo = (Resolve-Path "$PSScriptRoot\..\..").Path
$exe = if ($Label -eq "after") { "$repo\target\debug\piton-engine.exe" } else { if ($BeforeExe) { $BeforeExe } else { "$repo\..\zeron-before\target-before\debug\piton-engine.exe" } }
$c = "$repo\scripts\provider-update-rig\rigclient\target\debug\rigclient.exe"
if ($Port -in @(27654, 27655, 27871, 28654, 28871)) { throw "never the real engine's port" }

$run = "$rig\runs\$Label-$Row-$([guid]::NewGuid().ToString('N'))"
$data = "$run\data"; $home_ = "$run\home"
foreach ($d in $data, $home_, "$home_\AppData\Roaming", "$home_\AppData\Local", "$run\tmp") { New-Item -ItemType Directory -Force $d | Out-Null }

$vars = @{
  PITON_DATA_DIR = $data; PITON_IPC_PORT = "$Port"
  PITON_EDGE_URL = "http://127.0.0.1:1"; PITON_DISABLE_NOTIFICATIONS = "1"
  PITON_NO_LOGIN_SHELL = "1"
  USERPROFILE = $home_; HOME = $home_
  APPDATA = "$home_\AppData\Roaming"; LOCALAPPDATA = "$home_\AppData\Local"
  TEMP = "$run\tmp"; TMP = "$run\tmp"
  PATH = (@($ExtraPath) + @("C:\Windows\System32", "C:\Windows", "C:\Windows\System32\Wbem", "C:\Windows\System32\WindowsPowerShell\v1.0")) -join ";"
  RUST_LOG = "info,zeron_engine=debug"
}
$pins = @{ "claude-code"="CLAUDE_CODE_EXECUTABLE"; codex="CODEX_EXECUTABLE"; grok="GROK_EXECUTABLE"; devin="DEVIN_EXECUTABLE"
           fx="FX_EXECUTABLE"; hermes="HERMES_EXECUTABLE"; pi="PI_EXECUTABLE"; opencode="OPENCODE_EXECUTABLE"
           muse="MUSE_EXECUTABLE"; antigravity="ANTIGRAVITY_ACP_EXECUTABLE"; cursor="CURSOR_SDK_SHIM_EXECUTABLE" }
foreach ($h in $pins.Keys) { $vars[$pins[$h]] = if ($h -eq $Target) { $Launcher } else { "$run\not-installed\$h.exe" } }

$saved = @{}
foreach ($k in $vars.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $vars[$k]) }
$t0 = Get-Date
try {
  $engine = Start-Process -PassThru -NoNewWindow $exe -RedirectStandardOutput "$run\engine.out.log" -RedirectStandardError "$run\engine.err.log"
} finally {
  foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
}
"engine pid $($engine.Id) ($Label, $exe) port $Port"
$engine.Id | Out-File "$run\engine.pid"

$ErrorActionPreference = "Continue"
function Rc {
  param([Parameter(ValueFromRemainingArguments)] $rest)
  $a = $rest | ForEach-Object { "$_".Replace('"', '\"') }
  & $c @a 2>&1 | ForEach-Object { "$_" }
  if ($LASTEXITCODE -ne 0) { throw "rigclient failed: $($rest[0])" }
}
try {
foreach ($h in "claude-code","codex","cursor","devin","grok","hermes","pi","opencode","antigravity","muse","fx") {
  $on = if ($h -eq $Target) { 'true' } else { 'false' }
  $r = Rc call $Port $data SetHarnessEnabled "{`"harness`":`"$h`",`"enabled`":$on}"; "enable $h=$on -> " + ("$r" -replace '^(.{0,60}).*', '$1')
}
$sw = [Diagnostics.Stopwatch]::StartNew()
$check = Rc call $Port $data CheckHarnessUpdates "{`"harness`":`"$Target`"}"
"CHECK ({0:N2}s): {1}" -f $sw.Elapsed.TotalSeconds, ($check -join " ")
if ("$check" -match 'panicked') { throw "check call failed" }
$status = ($check -join " ") | ConvertFrom-Json -ErrorAction Stop
$targetStatus = $status | Where-Object { $_.harness -eq $Target }
if (-not $targetStatus) { throw "check returned no status for $Target" }
if ($targetStatus.canApply) { throw "provider check offered an in-app update" }
Rc watch $Port $data WatchHarnessUpdates "{}" $Seconds $Target

} finally {
  $null = & $c call $Port $data StopEngine "{}"
  if (-not $engine.WaitForExit(20000)) { "engine didn't stop; killing pid $($engine.Id)"; Stop-Process -Id $engine.Id -Force }
  "engine exited after {0:N1}s" -f ((Get-Date) - $t0).TotalSeconds
}
foreach ($k in $vars.Keys) { [Environment]::SetEnvironmentVariable($k, $vars[$k]) }
try {
  $va = if ($Target -eq "grok") { "version" } else { "--version" }
  "INSTALLED VERSION: " + ((& $Launcher $va 2>&1) -join " ")
} finally {
  foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
}

