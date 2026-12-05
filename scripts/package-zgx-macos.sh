#!/usr/bin/env bash
# Retained entrypoint; Piton variables and packaging rules apply.
set -euo pipefail
exec "$(dirname "${BASH_SOURCE[0]}")/package-piton-macos.sh" "$@"
