# Piton OSS download publication

These dependency-free Node.js scripts publish downloadable packages. Starting with
1.0.0, Piton clients read `piton/channels/stable.json` at the built-in HTTPS
origin `buddy-release.oss-cn-beijing.aliyuncs.com`. Desktop updates use the
platform archive, its size and SHA-256. Android opens the catalog's GitHub
artifact link. Changing the public origin or prefix requires a client change.
macOS and Windows packages are distributed through OSS. Android is for personal
download through the original GitHub Actions artifact ZIP containing the signed
APK; the publisher never uploads or reads an APK object on OSS.
The implementation is MIT and was written against the OSS public protocol;
it does not copy Buddy's release scripts.

## Build job contract

All jobs must build the same full commit and version. Place their files under:

```text
artifacts/
  macos-arm64/    # installer .dmg + archive .tar.gz
  windows-x64/    # installer *setup.exe + archive .zip
  android-arm64/  # installer .apk
```

File names must start with `piton-` and contain only ASCII letters, digits,
hyphens, underscores and dots. Generate each platform's `manifest.json` after
packaging/signing. `--root` is the common parent, not the platform directory:

```sh
node scripts/release/publish-oss.mjs metadata \
  --root artifacts --platform macos-arm64 --version 0.3.24 --commit "$COMMIT" \
  --file installer=piton-0.3.24-macos-arm64.dmg \
  --file archive=piton-0.3.24-macos-arm64-app.tar.gz
```

Windows uses `--platform windows-x64` and its two files. Android uses
`--platform android-arm64` and just `--file installer=piton-0.3.24-android-arm64.apk`.
Metadata format:

```json
{
  "schema": 1,
  "product": "piton",
  "version": "0.3.24",
  "commit": "0123456789012345678901234567890123456789",
  "platform": "android-arm64",
  "files": [
    {
      "kind": "installer",
      "file": "piton-0.3.24-android-arm64.apk",
      "size": 123,
      "sha256": "64 lowercase hexadecimal characters"
    }
  ]
}
```

Versions accept SemVer prereleases but no `+build` metadata. Preserve the platform
subdirectory when transferring Actions artifacts. The publisher checks all five
files and all three manifests before making any network request.

## Publisher configuration

| Environment | Meaning/default |
| --- | --- |
| `OSS_ACCESS_KEY_ID` | Required secret; never put in command arguments |
| `OSS_ACCESS_KEY_SECRET` | Required secret |
| `OSS_SECURITY_TOKEN` | Optional STS secret |
| `OSS_BUCKET` | `buddy-release` |
| `OSS_ENDPOINT` | Bucket origin, default `https://<bucket>.oss-cn-beijing.aliyuncs.com` |
| `OSS_PUBLIC_BASE` | Public bucket/CDN origin, default endpoint |
| `OSS_PREFIX` | `piton`; overrides must remain under `piton/` |
| `RELEASE_VERSION` | Optional expected version, checked against every manifest |
| `RELEASE_COMMIT` | Optional expected full lowercase commit, checked against every manifest |
| `PITON_ANDROID_ARTIFACT_URL` | Required for publish: `https://github.com/dcdyouget/Piton/actions/runs/<run-id>/artifacts/<artifact-id>` |
| `PITON_ANDROID_ARTIFACT_EXPIRES_AT` | Required for publish: GitHub artifact `expires_at`, a valid future UTC ISO timestamp |
| `GITHUB_STEP_SUMMARY` | Optional file receiving download links, sizes and SHA-256 hashes |

The AK/STS policy needs read/write on the Piton prefix, multipart initiate/upload/
complete/abort, and deletion of `piton/ci-check/*` for preflight cleanup. Public
GET and HEAD must work without credentials. Endpoints must use HTTPS; redirects
are never followed and credentials are sent only to `OSS_ENDPOINT`.

```sh
node scripts/release/publish-oss.mjs preflight
node scripts/release/publish-oss.mjs publish --root artifacts
```

Preflight uploads a unique `.txt` probe, verifies public bytes, and deletes it
even when verification fails. No custom domain is needed for Android because
Android is not distributed through OSS. Public HTTP errors report the object key and
sanitized OSS XML `Code`/`EC` when available, never raw response bodies or headers
(HEAD responses normally contain no XML body). Publish
validates all three platforms, five local files, and the Android reference before
any network request. It uploads only the four desktop files to
`piton/releases/<version>/<platform>/<file>`, checks public HEAD size
and streams public GET through SHA-256, then publishes an immutable version
`manifest.json`. Only after all validation and desktop public verification pass does it replace
`piton/channels/stable.json`. Both catalogs contain `purpose: "downloads"`.

Desktop catalog entries include `delivery: "oss"`. The Android entry includes
`delivery: "github-actions-artifact"`, `downloadFormat: "zip"`, `url`, and
`expiresAt` (normalized UTC ISO). Its `file`, `size`, and `sha256` describe the
**extracted signed APK**, not GitHub's enclosing ZIP. GitHub sign-in and access
to the repository may be required, and the download expires with the artifact.
The workflow must obtain the artifact URL and expiration from GitHub's API for
the same source run and downloaded Android artifact. The publisher validates
their syntax and expiration, while the workflow verifies the API association.
URLs with other repositories, query strings, fragments, or nonnumeric IDs are
rejected. Missing, invalid, or expired references fail before any OSS request.

Same-version identical content is safe to retry. Changed version manifests or
objects are rejected. New immutable uploads use `x-oss-forbid-overwrite` at PUT,
multipart initiation and completion; existing objects are verified against the
actual public bytes. The workflow must serialize publication to this prefix
(`concurrency`, no cancellation while publishing), because the stable catalog
is the one intentionally mutable object. A lower version cannot replace stable.
Reuse the same original Actions artifact URL and expiry for a source-run retry;
replacing the artifact reference changes the immutable manifest. An expired
artifact requires a new release version instead of rewriting the old catalog.

Files above 8 MiB use four concurrent 4 MiB parts. The uploader hashes the exact
uploaded bytes before completion, drains outstanding parts before aborting a
failed upload, and reports abort failures. Multipart retries resume at the
release level: completed immutable files are reused, incomplete uploads are
aborted. Nothing creates a Git tag, GitHub Release, or repository version commit.

## Local tests

```sh
node --test scripts/release/publish-oss.test.mjs
```

Tests use a localhost OSS-protocol fixture, temporary files and fake credentials.
They exercise real HTTP requests, multipart assembly/abort, public-byte hashing,
publication ordering, integrity failures and idempotence; they never contact OSS.
