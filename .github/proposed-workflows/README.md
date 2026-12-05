# Piton workflow review

GitHub Actions remains disabled in repository settings. This directory is a
review-only location, outside `.github/workflows`, and `.disabled` files are not
executable workflows. No workflow was enabled as part of the first macOS slice.

Upstream `.github/workflows` still contains automatic deployment, multi-platform
release, updater and scheduled jobs. Do not globally enable Actions before
archiving or replacing those workflows. In particular `deploy.yml`, `release.yml`,
`zgx-beta.yml`, and `zgx-build.yml` use upstream service/release conventions. The
old `package-zgx-macos.sh` entrypoint now requires Piton's package identities;
it does not support their `ZGX_*` arguments.

The proposed macOS-only workflow builds both executables from the checked-out
source using locked dependency graphs and local signing. Before activation,
review signing ownership, notarization, retention and artifact upload separately.
Do not add an update feed until Piton's signed distribution channel is ready.
