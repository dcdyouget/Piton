#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${1:-$ROOT/target/piton/android-core}"
mkdir -p "$OUT/kotlin" "$OUT/jniLibs"
cd "$ROOT"

LIB=""
if command -v cargo-ndk >/dev/null && [[ -n "${ANDROID_NDK_HOME:-}" ]]; then
  ABIS=()
  for abi in ${PITON_ANDROID_ABIS:-arm64-v8a}; do ABIS+=(-t "$abi"); done
  PROFILE="${PITON_ANDROID_PROFILE:-mobile}"
  LUAU=()
  if [[ "$PROFILE" == "mobile-dist" ]]; then LUAU=(LUAU_CXXFLAGS=-DNDEBUG); fi
  env ${LUAU[@]+"${LUAU[@]}"} cargo ndk "${ABIS[@]}" --link-libcxx-shared -o "$OUT/jniLibs" \
    build --locked -p zeron-mobile --lib --profile "$PROFILE"
  echo "jniLibs: $OUT/jniLibs"
  if [[ "$PROFILE" == "mobile-dist" ]]; then
    for abi in ${PITON_ANDROID_ABIS:-arm64-v8a}; do
      so="$OUT/jniLibs/$abi/libzeron_mobile.so"
      [[ -f "$so" ]] || { echo "error: no $so after the build" >&2; exit 1; }
      if LC_ALL=C grep -aqE 'VM[\\/]src[\\/]l[a-z]+\.cpp' "$so"; then
        echo "error: $so was built with Luau's asserts: build it with LUAU_CXXFLAGS=-DNDEBUG" >&2
        exit 1
      fi
    done
  fi
  first="$(set -- ${PITON_ANDROID_ABIS:-arm64-v8a}; echo "$1")"
  LIB="$OUT/jniLibs/$first/libzeron_mobile.so"
else
  echo "error: Android builds require cargo-ndk and ANDROID_NDK_HOME" >&2
  exit 1
fi

cargo build --locked -p zeron-mobile-bindgen --profile mobile
"$ROOT/target/mobile/uniffi-bindgen" generate --library "$LIB" --language kotlin \
  --metadata-no-deps --no-format --out-dir "$OUT/kotlin"
echo "kotlin bindings: $OUT/kotlin"
