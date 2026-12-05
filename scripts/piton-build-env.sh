#!/usr/bin/env bash
[[ -n "${BASH_VERSION:-}" ]] || { echo "Source this file with Bash" >&2; return 1; }
# Source from Piton's build scripts. This configures build tools only.
PITON_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
command -v cargo >/dev/null 2>&1 || export PATH="$HOME/.cargo/bin:$PATH"
if [[ -z "${ZIG:-}" && -x "$PITON_ROOT/.local/tools/zig-aarch64-macos-0.16.0/zig" ]]; then
  export ZIG="$PITON_ROOT/.local/tools/zig-aarch64-macos-0.16.0/zig"
fi
if [[ -x "$PITON_ROOT/.local/tools/cmake-python/cmake/data/bin/cmake" ]]; then
  export PATH="$PITON_ROOT/.local/tools/cmake-python/cmake/data/bin:$PATH"
fi
export LUAU_CXXFLAGS=-DNDEBUG
export MACOSX_DEPLOYMENT_TARGET=13.0
export ZGX_GHOSTTY_CACHE="$PITON_ROOT/.local/cache/ghostty"
export ZIG_GLOBAL_CACHE_DIR="$PITON_ROOT/.local/cache/zig"
export PITON_ENGINE_TARGET_DIR="${PITON_ENGINE_TARGET_DIR:-$PITON_ROOT/target}"
export PITON_APP_TARGET_DIR="${PITON_APP_TARGET_DIR:-$PITON_ROOT/target/piton/app}"
