#!/usr/bin/env bash
# Build only; never starts or installs the app/engine.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/piton-build-env.sh"
[[ "$(uname -s)" == Darwin ]] || { echo 'Piton packaging requires macOS' >&2; exit 1; }
command -v cmake >/dev/null 2>&1 || { echo "CMake is required; see docs/piton/BUILD.md for the checkout-local installation" >&2; exit 1; }
xcrun --find clang >/dev/null
zig_version="$("${ZIG:-zig}" version)"
[[ "$zig_version" == 0.16.* ]] || { echo "Ghostty requires Zig 0.16, found $zig_version" >&2; exit 1; }
PITON_VERSION="${PITON_VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$PITON_ROOT/Cargo.toml" | head -1)}"
export PITON_ENGINE_VERSION="$PITON_VERSION" PITON_BETA_VERSION="$PITON_VERSION"
cargo build --manifest-path "$PITON_ROOT/Cargo.toml" --release --locked \
  --target-dir "$PITON_ENGINE_TARGET_DIR" -p zeron --bin piton-engine
(cd "$PITON_ROOT/apps/zgx" && cargo build --release --locked --features beta \
  --bin piton-zgx --target-dir "$PITON_APP_TARGET_DIR")
printf 'Built engine: %s\nBuilt app: %s\n' "$PITON_ENGINE_TARGET_DIR/release/piton-engine" "$PITON_APP_TARGET_DIR/release/piton-zgx"
