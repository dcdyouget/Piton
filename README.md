# Piton

Piton is a personal, local-first coding-agent workspace derived from [Zeron](https://github.com/zeronsh/zeron). It retains the upstream repository history and MIT license. Starting with 1.0.1, Piton supports Apple Silicon Macs and Android arm64 devices. Linux can host the optional self-hosted relay.

Use local agents without a Piton account. To connect trusted devices, open **Settings → Link**, enter your own server domain and join key, and connect. Provider sign-ins (Claude, Codex and others) remain independent.

## Data boundaries

- Release data: `~/.piton`; development data: `~/.piton-staging`.
- Local transcripts stay in the local profile. Linking does not upload, merge or delete them. Disconnecting returns to that profile.
- Linked profiles are isolated by normalized endpoint and stable server, space and user identity. Rotating a key does not change their ownership.
- Join keys use private local JSON files under the Piton data directory, following the original desktop credential-storage approach. Link configuration stores only endpoint and stable identity.
- Devices in one linked space are trusted peers under the upstream workspace-control model.
- Changing a link restarts the engine. Finish active work and close terminals first.

Piton does not reuse, migrate or control Zeron data or its engine. Its bundle, IPC, CLI, environment variables, plugins, templates and update paths are separate. Upstream product accounts, commercial Cloud/Vault, billing, public cards and remote web previews are disabled. Local terminal streams and provider callbacks remain.

## Download and update

Choose your platform from the [stable download catalog](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json).

- **Apple Silicon Mac** — Download the DMG and drag Piton into Applications. Mac users on 1.0.0 or later can also open **Settings → About & updates**, download the verified update and restart once chats, commands and terminals have finished.
- **Android arm64** — Open the catalog’s Android artifact link, sign in to GitHub, download the ZIP and extract the signed APK. Open the APK on the phone and confirm installation. Versions with an update checker can open the same download from **Settings → About → Check for updates**.

Install the new package manually when upgrading from 0.3.24 on either platform. The Windows x64 installer and portable ZIP from 0.3.24 remain in the [historical download record](docs/piton/RELEASE.md#0324-最终产物).

## Build and run

For build prerequisites and tested configurations, see the [build instructions](docs/piton/BUILD.md) and [end-to-end coverage](docs/piton/E2E.md).

```sh
# From this repository; requires Rust and the documented macOS dependencies.
cargo build -p zeron --bin piton-engine
# ZGX is a separate Cargo workspace. The package/crate names remain internal.
bash scripts/build-piton-macos.sh
bash scripts/package-piton-macos.sh
```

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
