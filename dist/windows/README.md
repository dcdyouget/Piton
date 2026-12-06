# Piton for Windows x64 (0.3.24 archive)

Windows packages from 0.3.24 are available in the [historical download record](../../docs/piton/RELEASE.md#0324-最终产物). Starting with 1.0.1, release builds target macOS and Android.

Build on Windows with PowerShell 7, Rust's `x86_64-pc-windows-msvc` target,
Visual Studio 2022 C++ tools and Windows SDK, CMake, and Inno Setup 6.
The 0.3.24 release used `windows-2022`.

```powershell
pwsh ./scripts/package-piton-windows.ps1
# Or build and package separately:
pwsh ./scripts/build-piton-windows.ps1
pwsh ./scripts/package-piton-windows.ps1 -SkipBuild
```

Both scripts accept `-Version`, defaulting to the root workspace version.
An optional `-beta.n` suffix must retain the same core version. Packaging
checks both executable identities, versions and x64 architecture, and includes
the Visual C++ runtime beside the app and engine for portable use.

Artifacts are written to `target/piton/windows-package/`:

- `piton-<version>-windows-x64.zip`
- `piton-<version>-windows-x64-setup.exe`
- `SHA256SUMS.txt`

The installer is per user under `%LOCALAPPDATA%\Programs\Piton`. Its installer
ID, `piton:` URL scheme, shortcuts, and `com.dcdyouget.piton` AppUserModelID
are separate from Zeron. User data defaults to `%LOCALAPPDATA%\Piton`, with
the same `PITON_DATA_DIR` override as the CLI. Uninstall does not delete user
data. The bundled engine is `beta/<version>/engine/piton-engine.exe`.
Both the installed and portable desktop app use the Piton stable OSS catalog
for updates. Piton stages the matching ZIP, verifies its checksum and probes
the app and engine versions before installing. These scripts build unsigned
artifacts. Publishing is a separate release workflow step.

Link credentials use files protected by a current-user-only Windows DACL,
with parent ACL inheritance disabled. Shared credentials and reparse points
are refused on reads. Credential writes set the private ACL before storing
content. This uses Windows filesystem security APIs, not Credential Manager.
The Windows-only Link tests cover writes under a shared parent, rejection of
a broadened file ACL, rotation, and deletion.

`piton.ico` contains 16, 24, 32, 48, 64, 128, and 256 pixel frames converted
from `../macos/piton-icon-1024.png`. Both desktop and CLI/engine build scripts
embed `piton.rc`, including the build version and Piton product identity.
The installer uses the same icon. The old `zeron.*` resources and
`scripts/package-windows.ps1` remain upstream reference material and are not
used by the Piton pipeline.

Local macOS static inspection is not a Windows build or runtime test. Windows
CI must compile the target, run `cargo test --locked -p piton-link --lib`, and
produce the packages. After packaging, the workflow runs
`scripts/test-piton-windows-package.ps1`: it requires a GitHub-hosted temporary
Windows VM and refuses any existing Piton installer registration, URL scheme,
or shortcuts. It installs silently into a unique `RUNNER_TEMP` path containing
spaces and Unicode, checks app/engine versions and package resources, and
uninstalls in a `finally` block. Isolated data sentinels must survive uninstall.
The fixture directory retains the install/uninstall logs and a JSON result
until the temporary VM is discarded. Neither the GUI nor an engine service
is started; GUI smoke testing remains separate.
