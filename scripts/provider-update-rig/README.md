# Provider check rig

Checks provider discovery, installed versions, and update availability against a
throwaway Piton engine. Provider installation and update execution have been
removed from Piton; the historical directory name is retained for existing links.

The POSIX rig uses fake Grok executables and needs no Node, package manager,
provider installation, or vendor download. Each run has a new directory, home,
data directory, temp directory, and port. It sets `PITON_DATA_DIR`,
`PITON_IPC_PORT`, and `PITON_NO_LOGIN_SHELL=1`; every other provider is pinned to
a nonexistent path. It stops only the process group it started. Keep the run
artifacts in a scratch directory, separate from any real Piton or Zeron data.

## Build and run

From the repository root:

```sh
ZGX_CHECK=0 cargo build -p zeron --bin piton-engine
cargo build --manifest-path scripts/provider-update-rig/rigclient/Cargo.toml
python3 scripts/provider-update-rig/rig_test.py
python3 scripts/provider-update-rig/rig.py target/debug/piton-engine
```

Use `--client PATH` or `RIGCLIENT` for a different rigclient build. `--dir PATH`
or `RIG_DIR` chooses a scratch parent; each scenario creates its own unique
subdirectory. With neither option, the rig creates a temporary parent. Engine
logs remain there for inspection. Specific scenarios can be listed after the
engine path:

```sh
python3 scripts/provider-update-rig/rig.py target/debug/piton-engine available external_update
```

| Scenario | Verification |
| --- | --- |
| `available` | Installed 1.0.0, latest 1.1.0, phase `available`, `canApply=false` |
| `current` | Installed and latest 1.1.0, phase `current`, `canApply=false` |
| `external_update` | The rig replaces the fake CLI after the first check; a second check detects 1.1.0 and phase `current` |
| `missing` | `ListHarnesses` reports the provider absent and does not create its executable |

For installed scenarios, the rig calls `CheckHarnessUpdates`, observes
`WatchHarnessUpdates`, and verifies that checking leaves the executable
unchanged. The fake CLI records any command other than `version`, `--version`,
or `update --check`, and the rig fails if such a command runs. The external
replacement is a test fixture operation, not an engine update request.

## Windows

`windows-row.ps1` checks an explicitly supplied executable and watches its
status. It never applies an update. It uses isolated `PITON_DATA_DIR`,
`USERPROFILE`, `HOME`, app-data and temp directories, pins all other providers,
and refuses the normal Piton and reserved Zeron ports. It retains the old
`before`/`after` labels for comparing binaries; `-BeforeExe` selects a comparison
engine. `after` uses `target\debug\piton-engine.exe`.

```powershell
& scripts\provider-update-rig\windows-row.ps1 -Label after -Row grok-check `
  -Target grok -Launcher "$env:TEMP\provider-fixture\grok.cmd"
```

A minimal fixture (create it outside any real provider install):

```bat
@echo off
if "%~1"=="version" (echo grok 1.0.0& exit /b 0)
if "%~1 %~2"=="update --check" (echo Latest Grok release: 1.1.0& exit /b 0)
exit /b 2
```

Expect `available`, installed version 1.0.0, latest version 1.1.0, and
`canApply=false`. Change the fixture's version to 1.1.0 and run again to check
`current`. `-ExtraPath` supplies any runtime required by an existing launcher.
The Python rig is POSIX-only; the Windows runner requires PowerShell 5.1 or later.
