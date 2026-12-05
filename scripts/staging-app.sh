#!/usr/bin/env bash
# Explicit development launch; uses only Piton's staging profile and engine.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/piton-build-env.sh"
unset PITON_APP PITON_ORIGIN PITON_MANAGED_ENGINE PITON_DATA_DIR PITON_IPC_PORT \
  PITON_EDGE_URL PITON_CALLBACK_PORT PITON_IPC_TOKEN PITON_IPC_TOKEN_FILE
export PITON_ZGX_ENV=staging
export PITON_ZGX_ENGINE_PORT=28871
export PITON_ZGX_ENGINE_DATA="$HOME/.piton-staging"
export PITON_ZGX_ENGINE_BIN="$PITON_ENGINE_TARGET_DIR/release/piton-engine"
cargo build --manifest-path "$PITON_ROOT/Cargo.toml" --locked --release \
  --target-dir "$PITON_ENGINE_TARGET_DIR" -p zeron --bin piton-engine
cd "$PITON_ROOT/apps/zgx"
if [[ "$#" == 0 ]]; then set -- main; fi
exec cargo run --locked --release --bin piton-zgx --target-dir "$PITON_APP_TARGET_DIR" -- "$@"
