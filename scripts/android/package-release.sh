#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${1:-$ROOT/target/piton/android-package}"
[[ "$OUT" = /* ]] || OUT="$ROOT/$OUT"
for name in PITON_ANDROID_KEYSTORE PITON_ANDROID_KEYSTORE_PASSWORD PITON_ANDROID_KEY_ALIAS PITON_ANDROID_KEY_PASSWORD; do
  [[ -n "${!name:-}" ]] || { echo "error: $name is required for a signed Piton release" >&2; exit 1; }
done
[[ -f "$PITON_ANDROID_KEYSTORE" ]] || { echo 'error: Piton release keystore is missing' >&2; exit 1; }
export PITON_ANDROID_ABIS=arm64-v8a
export PITON_ANDROID_PROFILE="${PITON_ANDROID_PROFILE:-mobile-dist}"
VERSION="$(python3 -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1],"rb"))["workspace"]["package"]["version"])' "$ROOT/Cargo.toml")"
cd "$ROOT/apps/android"
./gradlew --no-daemon :app:assembleRelease -PpitonVersionCode="${PITON_ANDROID_VERSION_CODE:-1}"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
[[ -n "$SDK" ]] || { echo 'error: ANDROID_HOME is required to verify the release APK' >&2; exit 1; }
"$SDK/build-tools/37.0.0/apksigner" verify app/build/outputs/apk/release/app-release.apk
mkdir -p "$OUT"
cp app/build/outputs/apk/release/app-release.apk "$OUT/piton-$VERSION-android-arm64.apk"
python3 - "$OUT/piton-$VERSION-android-arm64.apk" <<'PY'
import hashlib,pathlib,sys
p=pathlib.Path(sys.argv[1])
p.with_suffix(p.suffix+'.sha256').write_text(hashlib.sha256(p.read_bytes()).hexdigest()+'  '+p.name+'\n')
PY
printf 'Signed APK: %s\n' "$OUT/piton-$VERSION-android-arm64.apk"
