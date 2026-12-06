# Agent discovery and version checks

Piton uses provider CLIs installed by the user on the selected device. Settings
shows whether each provider is installed and its detected version, and can check
for newer versions. Installing and updating providers happens outside Piton,
using the provider’s documented setup or original package manager.

Discovery, listing, login preflight, and version checks do not install or update
a provider. Missing executables produce setup guidance. Provider update status
keeps `canApply` false; update preferences support notifications or off. Saved
automatic-update preferences are treated as notifications. There is no provider
installation or update execution RPC or desktop action. Authentication remains a
separate step.

## Muse Code

`muse::MuseHarness` drives `muse serve` over the Muse Session Protocol (MSP):
newline-delimited JSON-RPC 2.0 on stdio, the wire Muse's own TypeScript SDK
(`@muse-code/sdk`) speaks. Every state-changing method is a command carrying a
client-minted UUIDv7 `commandId`; a fresh turn's id is its `turn/start` command
id. A runtime is one host with one session (`session/start`, or
`session/resume` by id); turns end on `turn/completed`, including the wake turns
Muse starts when background subagents finish. Later prompts are
`turn/start` with `ifBusy: "steer"`, stops are `turn/interrupt`, approvals are
answered from the host's own choices, and questions reach the user through
`request_input`. Models (`model/list`) and titles run on a read-only host
(`--disable-shell --disable-write --no-session-log`). The host's environment
drops an inherited `META_API_KEY` and sets `MUSE_NO_AUTO_UPDATE=1`.

`tests/muse.rs` replays sessions recorded from a real Muse Code 1.4.x host
(`tests/fixtures/muse/*.ndjson`, through `fake-muse.py`).

## Verification

The harness and engine tests cover passive discovery, missing executables,
version detection, update availability, and compatibility with saved settings.
The isolated [provider check rig](../../scripts/provider-update-rig/README.md)
checks the public detection and update-status RPCs against fake local CLIs. It
also replaces a fake CLI externally and verifies that the next check sees the
new version. It does not download or install provider packages.

## fx

fx uses its native `fx acp` server. Install on macOS/Linux with
`curl -fsSL https://fx.sh/setup.sh | bash`, then run `fx login` or `fx setup`
in a terminal to configure the model provider. Zeron detects PATH and
`~/.local/bin/fx`; `FX_EXECUTABLE` overrides the executable.

Models and reasoning levels come from ACP. The provider selector is excluded
from model discovery. Explicit model selections are sent to fx and errors
propagate instead of silently running a different model. Skills use the existing
host discovery for `.agents/skills`, `.claude/skills`, and `.fx/skills`.

Zeron writes fx's `ask` policy before every prompt, including resumed sessions:
some fx releases report ask while retaining a saved automatic policy. Zeron then
decides permissions: Supervised presents requests to the user; Full access
approves them. Streaming, tool calls, cancellation and session loading use the
shared ACP driver. Login and updates remain CLI-managed.
