# Piton for Android

Android is a viewport onto the Piton device network. It can follow sessions and
control agents running on linked desktop devices; it does not host a local coding
agent. The existing Compose UI, Rust transcript layout, remote terminal and
Provider operations are retained.

The first screen and Settings → Link accept a self-hosted HTTPS server and link
key. The shared `piton-link` verifier checks `/link/identity`, rejects redirects
and invalid identities, and uses Authorization headers. No WorkOS or official
Zeron account is used. Link keys stay in an atomic 0600 file in the app's private
`noBackupFilesDir`, never in URLs, logs or saved form state. Android backup is off.

Release application ID is `com.dcdyouget.piton`; debug adds `.debug`. These Android
sandboxes are independent of Zeron. A full UUID device ID survives reconnects.
Session databases and drafts use the stable server/space identity's profile hash,
not the key. Rotating a key keeps the same history, changing servers selects a
separate profile, and disconnecting keeps cached history. Nothing migrates or
removes Zeron data. Commercial Cloud/Vault/billing and web preview entries are
not offered; Provider login remains a remote desktop Provider operation.

## Build

Requires JDK 21, Android SDK platform 37, build-tools 37.0.0, NDK 29.0.14206865,
Rust 1.96.0 with `aarch64-linux-android`, `cargo-ndk`, Python 3 and `rsvg-convert`.
Set `ANDROID_HOME` and `ANDROID_NDK_HOME` to the SDK/NDK directories.

```sh
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked
cd apps/android
./gradlew --no-daemon :app:assembleDebug
```

The build produces Android libraries and Kotlin bindings in
`target/piton/android-core`. `-PpitonSkipCore` reuses an existing native library.
`PITON_ANDROID_ABIS` defaults to `arm64-v8a`; tests on another architecture must
explicitly install its Rust target. Native library and UniFFI names remain
internal compatibility identifiers, not application IDs or storage namespaces.

## Checking for updates

Open **Settings → About → Check for updates**. Piton compares the installed app
version with the public stable download catalog. For a newer Android release,
tap **Open GitHub**, sign in, download the artifact ZIP and extract the signed
APK. Open the APK to start the Android package installer. An expired artifact
requires a fresh download from a later publication.

## Signed release

Provide an independent Piton keystore and these environment variables through a
secure build environment: `PITON_ANDROID_KEYSTORE`,
`PITON_ANDROID_KEYSTORE_PASSWORD`, `PITON_ANDROID_KEY_ALIAS`,
`PITON_ANDROID_KEY_PASSWORD`. `PITON_ANDROID_VERSION_CODE` must increase for each
published build. Missing signing configuration fails; there is no debug fallback.

```sh
bash scripts/android/package-release.sh
```

This builds the arm64 `mobile-dist` core and release APK, verifies its signature,
and writes `target/piton/android-package/piton-<version>-android-arm64.apk` plus
SHA-256. An optional argument chooses an output directory. GitHub Actions and OSS
publishing are maintained in the repository's release workflow, separately from
this script. Never print signing or link credentials in build output.

## Validation scope

Shared mobile Rust core check and the static Link bearer identity/redaction test
have passed locally. Android Gradle/native compilation and device smoke results
are recorded when complete; a compiled APK alone does not establish working
cross-device sessions, Provider callbacks or terminal behavior.
