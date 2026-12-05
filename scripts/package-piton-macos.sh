#!/usr/bin/env bash
# Local packaging only. No app launch, installation, upload, or notarization.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/piton-build-env.sh"
die() { echo "$*" >&2; exit 1; }
[[ "$(uname -s)" == Darwin ]] || die 'Piton packaging requires macOS'
KIND="${PITON_PACKAGE_KIND:-release}"
[[ "$KIND" == release || "$KIND" == development ]] || die 'PITON_PACKAGE_KIND must be release or development'
if [[ "$KIND" == development ]]; then
  [[ "${PITON_SKIP_BUILD:-0}" == 1 ]] || die 'Development packaging requires explicitly prebuilt binaries (PITON_SKIP_BUILD=1)'
  [[ -z "${PITON_CODESIGN_IDENTITY:-}" ]] || die 'Development packages use ad-hoc signing only'
fi
WORKSPACE="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$PITON_ROOT/Cargo.toml" | head -1)"
VERSION="${PITON_VERSION:-$WORKSPACE}"
[[ "$VERSION" =~ ^([0-9]+\.[0-9]+\.[0-9]+)(-beta\.([0-9]+))?$ ]] || die 'PITON_VERSION must be x.y.z or x.y.z-beta.n'
CORE="${BASH_REMATCH[1]}"
NUMBER="${BASH_REMATCH[3]}"
[[ "$CORE" == "$WORKSPACE" ]] || die "Version $VERSION does not match workspace $WORKSPACE"
if [[ -n "$NUMBER" ]]; then
  (( 10#$NUMBER < 9999 )) || die 'Beta build number must be below 9999'
fi
# Building both halves from the current checkout prevents bundling a downloaded upstream engine.
if [[ "${PITON_SKIP_BUILD:-0}" != 1 ]]; then
  PITON_VERSION="$VERSION" "$PITON_ROOT/scripts/build-piton-macos.sh"
fi
ENGINE_BIN="${PITON_ENGINE:-$PITON_ENGINE_TARGET_DIR/release/piton-engine}"
APP_BIN="${PITON_APP_BIN:-$PITON_APP_TARGET_DIR/release/piton-zgx}"
for bin in "$APP_BIN" "$ENGINE_BIN"; do
  [[ -x "$bin" ]] || die "Missing built executable: $bin"
  # Reject official services/update identities before executing even --version.
  # Old data-path strings are required by runtime rejection guards, so they are not forbidden here.
  FORBIDDEN='https?://(staging\.|edge\.|api\.|releases\.)?zeron\.sh|github\.com/repos/zeronsh/zeron/releases|github\.com/zeronsh/zeron/releases|client_01K[A-Z0-9]+|sh\.zeron\.app'
  if LC_ALL=C grep -aqE "$FORBIDDEN" "$bin"; then
    die "Refusing $bin: upstream runtime identity or official endpoint remains; audit before packaging"
  fi
  if LC_ALL=C grep -aqE 'VM[\\/]src[\\/]l[a-z]+\.cpp|Luau was built with its asserts' "$bin"; then
    [[ "$KIND" == development ]] || die "Luau assertions enabled in $bin"
    echo "Development-only package: Luau assertion markers present in $bin" >&2
  fi
done
[[ "$("$APP_BIN" --version)" == "piton $VERSION" ]] || die 'App version/identity does not match Piton package'
ENGINE_VERSION="$("$ENGINE_BIN" --version | sed -n 's/^piton-engine //p')"
[[ "$ENGINE_VERSION" == "$VERSION" ]] || die 'Engine version/identity does not match Piton package'
OUT="$PITON_ROOT/target/piton/package"
[[ "$KIND" != development ]] || OUT="$PITON_ROOT/target/piton/development-package"
ARCH="$(uname -m)"
FLAVOR=""
[[ "$KIND" != development ]] || FLAVOR="-development"
APP="$OUT/Piton.app"
TARBALL="$OUT/piton-$VERSION$FLAVOR-macos-$ARCH-app.tar.gz"
DMG="$OUT/piton-$VERSION$FLAVOR-macos-$ARCH.dmg"
mkdir -p "$OUT"
# Only fixed paths under this checkout are replaced.
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m 755 "$APP_BIN" "$APP/Contents/MacOS/piton"
install -m 755 "$ENGINE_BIN" "$APP/Contents/MacOS/Piton Engine"
PLIST="$APP/Contents/Info.plist"
sed "s/__VERSION__/$CORE/g" "$PITON_ROOT/dist/macos/Info.plist" > "$PLIST"
plutil -replace CFBundleVersion -string "$CORE.${NUMBER:-9999}" "$PLIST"
plutil -replace PitonEngineVersion -string "$ENGINE_VERSION" "$PLIST"
plutil -replace PitonVersion -string "$VERSION" "$PLIST"
plutil -insert PitonBuildKind -string "$KIND" "$PLIST"
plutil -lint "$PLIST"
rsync -a --exclude '.zgx/' --exclude '/tests/' --exclude '.lock' --exclude '.DS_Store' \
  "$PITON_ROOT/apps/zgx/ui/" "$APP/Contents/Resources/ui/"
rsync -a --exclude '.zgx/' --exclude '.DS_Store' \
  "$PITON_ROOT/apps/zgx/plugins-builtin/" "$APP/Contents/Resources/plugins-builtin/"
for dir in "$APP/Contents/Resources/plugins-builtin/"*/; do
  [[ -d "$dir" ]] || continue
  cp "$PITON_ROOT/apps/zgx/plugins-sdk/zeron.luau" "$dir/zeron.luau"
done
mkdir -p "$APP/Contents/Resources/licenses/fonts"
cp "$PITON_ROOT/assets/fonts/licenses/"* "$PITON_ROOT/apps/zgx/fonts/"*-OFL.txt "$APP/Contents/Resources/licenses/fonts/"
cp "$PITON_ROOT/THIRD_PARTY_NOTICES.md" "$PITON_ROOT/LICENSE" "$APP/Contents/Resources/licenses/"
cp "$PITON_ROOT/crates/voice/NOTICE.md" "$APP/Contents/Resources/licenses/speech-models.txt"
cp "$PITON_ROOT/dist/macos/About.txt" "$APP/Contents/Resources/About.txt"
if [[ "$KIND" == development ]]; then
  printf '\nDevelopment build for isolated local verification; not a release.\n' >> "$APP/Contents/Resources/About.txt"
fi
"$PITON_ROOT/scripts/macos-app-icon.sh" "$APP/Contents/Resources"
ENTITLEMENTS="$PITON_ROOT/dist/macos/Piton.entitlements"
SIGN_ARGS=(--force --entitlements "$ENTITLEMENTS" --sign "${PITON_CODESIGN_IDENTITY:--}")
if [[ -n "${PITON_CODESIGN_IDENTITY:-}" ]]; then
  SIGN_ARGS+=(--options runtime --timestamp)
fi
codesign "${SIGN_ARGS[@]}" --identifier com.dcdyouget.piton.engine "$APP/Contents/MacOS/Piton Engine"
codesign "${SIGN_ARGS[@]}" "$APP"
codesign --verify --strict --verbose=2 "$APP"
tar -czf "$TARBALL" -C "$OUT" Piton.app
if [[ "${PITON_DMG:-1}" == 1 ]]; then
  STAGE="$(mktemp -d "$OUT/piton-dmg.XXXXXX")"
  trap 'rm -rf "$STAGE"' EXIT
  ditto "$APP" "$STAGE/Piton.app"
  ln -s /Applications "$STAGE/Applications"
  hdiutil create -ov -format UDZO -volname Piton -srcfolder "$STAGE" "$DMG"
  hdiutil verify "$DMG"
fi
CHECKSUMS="$OUT/piton-$VERSION$FLAVOR-macos-$ARCH-SHA256SUMS.txt"
(cd "$OUT" && shasum -a 256 "$(basename "$TARBALL")") > "$CHECKSUMS"
if [[ "${PITON_DMG:-1}" == 1 ]]; then
  (cd "$OUT" && shasum -a 256 "$(basename "$DMG")") >> "$CHECKSUMS"
fi
printf 'Packaged: %s\n' "$TARBALL"
printf 'Checksums: %s\n' "$CHECKSUMS"
[[ "${PITON_DMG:-1}" != 1 ]] || printf 'Packaged: %s\n' "$DMG"
printf 'Package kind: %s\n' "$KIND"
printf 'Local artifact only; signing identity: %s. No notarization or publication performed.\n' "${PITON_CODESIGN_IDENTITY:-ad-hoc}"
