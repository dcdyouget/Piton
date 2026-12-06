# Piton

Piton is a personal, local-first coding-agent workspace derived from [Zeron](https://github.com/zeronsh/zeron). It retains the upstream repository history and MIT license. Release packages are available for Apple Silicon Macs, Windows x64 and Android arm64, with an optional self-hosted Linux relay.

Use local agents without a Piton account. To connect trusted devices, open **Settings → Link**, enter your own server domain and join key, and connect. Provider sign-ins (Claude, Codex and others) remain independent.

## Data boundaries

- Release data: `~/.piton`; development data: `~/.piton-staging`.
- Local transcripts stay in the local profile. Linking does not upload, merge or delete them. Disconnecting returns to that profile.
- Linked profiles are isolated by normalized endpoint and stable server, space and user identity. Rotating a key does not change their ownership.
- Join keys use private local JSON files under the Piton data directory, following the original desktop credential-storage approach. Link configuration stores only endpoint and stable identity.
- Devices in one linked space are trusted peers under the upstream workspace-control model.
- Changing a link restarts the engine. Finish active work and close terminals first.

Piton does not reuse, migrate or control Zeron data or its engine. Its bundle, IPC, CLI, environment variables, plugins, templates and update paths are separate. Upstream product accounts, commercial Cloud/Vault, billing, public cards and remote web previews are disabled. Local terminal streams and provider callbacks remain.

## Build and run

This checkout is under active first-release development. See [implementation status](docs/piton/IMPLEMENTATION.md), [build instructions](docs/piton/BUILD.md) and [actual end-to-end coverage](docs/piton/E2E.md) before treating it as a released product.

```sh
# From this repository; requires Rust and the documented macOS dependencies.
cargo build -p zeron --bin piton-engine
# ZGX is a separate Cargo workspace. The package/crate names remain internal.
bash scripts/build-piton-macos.sh
bash scripts/package-piton-macos.sh
```

Install the first update-capable version (1.0.0) manually. For subsequent releases,
open **Settings → About & updates** in the desktop app to download the verified archive and
restart. Android Settings can check for a release and open its GitHub artifact.
Download the ZIP, extract the signed APK and confirm installation on the phone.

## Self-hosting

The relay uses open-source workerd with SQLite-backed Durable Objects. It reuses the upstream registry, chat and device protocols, with a separate authenticated Piton entry point and SQLite attachment storage. See [relay setup, backups and rollback](docs/piton/EDGE.md). Production endpoints require HTTPS. Join and management keys are separate.

The manual **Piton release** GitHub Actions workflow builds the clients and
publishes the stable download catalog. See the [release guide](docs/piton/RELEASE.md).

## Project notes

- [First-release scope and acceptance](docs/piton/PLAN.md)
- [Identity and storage mapping](docs/piton/IDENTITY.md)
- [Link lifecycle](docs/piton/LINK.md)
- [Retained and removed features](docs/piton/FEATURES.md)
- [中文说明](README.zh-CN.md)

Piton is an independent derivative, not an official Zeron release. Upstream authors' rights and attribution are preserved in [LICENSE](LICENSE) and Git history. Internal `zeron_*` crate names and compatible protocol identifiers remain where they do not affect product display, storage or runtime isolation.
