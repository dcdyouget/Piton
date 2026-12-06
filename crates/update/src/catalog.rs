//! The desktop updater trusts a single HTTPS origin and the Piton release prefix.
use anyhow::{Context as _, ensure};
use serde::Deserialize;

use crate::{FileMeta, Manifest};

pub const STABLE_CATALOG: &str =
    "https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json";
const RELEASE_ROOT: &str = "https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Platform {
    MacArm64,
    WindowsX64,
}

impl Platform {
    pub(crate) fn native() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => Some(Self::MacArm64),
            ("windows", "x86_64") => Some(Self::WindowsX64),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::MacArm64 => "macos-arm64",
            Self::WindowsX64 => "windows-x64",
        }
    }

    fn archive(self, version: &str) -> String {
        match self {
            Self::MacArm64 => format!("piton-{version}-macos-arm64-app.tar.gz"),
            Self::WindowsX64 => format!("piton-{version}-windows-x64.zip"),
        }
    }

    pub(crate) fn archive_url(self, version: &str, file: &str) -> anyhow::Result<String> {
        ensure!(
            stable_version(version) && file == self.archive(version),
            "invalid Piton archive name"
        );
        Ok(format!("{RELEASE_ROOT}/{version}/{}/{file}", self.name()))
    }
}

fn stable_version(value: &str) -> bool {
    let mut parts = value.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|part| {
            part.parse::<u64>().is_ok()
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'))
        })
    }) && parts.next().is_none()
}

#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    product: String,
    purpose: String,
    version: String,
    commit: String,
    artifacts: Vec<Artifact>,
}

#[derive(Deserialize)]
struct Artifact {
    platform: String,
    kind: String,
    delivery: String,
    file: String,
    url: String,
    size: u64,
    sha256: String,
}

pub(crate) fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn parse(bytes: &[u8], platform: Platform) -> anyhow::Result<Manifest> {
    let catalog: Catalog =
        serde_json::from_slice(bytes).context("reading the Piton stable catalog")?;
    ensure!(
        catalog.schema == 1 && catalog.product == "piton" && catalog.purpose == "downloads",
        "unrecognized Piton release catalog"
    );
    ensure!(
        stable_version(&catalog.version),
        "invalid Piton stable version"
    );
    ensure!(
        catalog.commit.len() == 40 && catalog.commit.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid Piton source commit"
    );
    let mut entries = catalog
        .artifacts
        .into_iter()
        .filter(|entry| entry.platform == platform.name() && entry.kind == "archive");
    let archive = entries
        .next()
        .context("no update archive for this platform")?;
    ensure!(entries.next().is_none(), "ambiguous Piton update archive");
    ensure!(
        archive.delivery == "oss"
            && archive.url == platform.archive_url(&catalog.version, &archive.file)?,
        "Piton update archive is outside its published OSS location"
    );
    ensure!(
        archive.size > 0 && valid_digest(&archive.sha256),
        "invalid archive size or SHA-256"
    );
    Ok(Manifest {
        version: catalog.version,
        files: [(
            archive.file,
            FileMeta {
                size: archive.size,
                sha256: Some(archive.sha256),
            },
        )]
        .into(),
        ..Manifest::default()
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    use std::path::Path;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    pub(crate) fn catalog(version: &str, bytes: &[u8]) -> Value {
        let artifacts: Vec<_> = [Platform::MacArm64, Platform::WindowsX64]
            .into_iter()
            .map(|platform| {
                let file = platform.archive(version);
                json!({"platform":platform.name(), "kind":"archive", "delivery":"oss",
                "file":file, "url":platform.archive_url(version, &file).unwrap(),
                "size":bytes.len(), "sha256":format!("{:x}", Sha256::digest(bytes))})
            })
            .collect();
        json!({"schema":1, "product":"piton", "purpose":"downloads", "version":version,
            "commit":"a".repeat(40), "artifacts":artifacts})
    }

    pub(crate) fn plist(version: &str) -> String {
        include_str!("../../../dist/macos/Info.plist")
            .replace("__VERSION__", version)
            .replace(
                "</dict>\n</plist>",
                "<key>PitonBuildKind</key><string>release</string></dict></plist>",
            )
    }

    #[test]
    fn only_the_exact_published_desktop_archive_is_accepted() {
        let valid = catalog("1.0.1", b"archive");
        let decode = |v: &Value| parse(&serde_json::to_vec(v).unwrap(), Platform::MacArm64);
        let manifest = decode(&valid).unwrap();
        assert_eq!(manifest.files.len(), 1);
        assert_eq!(manifest.files["piton-1.0.1-macos-arm64-app.tar.gz"].size, 7);
        let windows = parse(&serde_json::to_vec(&valid).unwrap(), Platform::WindowsX64).unwrap();
        assert!(windows.files.contains_key("piton-1.0.1-windows-x64.zip"));
        for (key, wrong) in [
            ("schema", json!(2)),
            ("product", json!("another-app")),
            ("purpose", json!("other")),
            ("version", json!("1.0.1-beta.1")),
            ("version", json!("../1.0.1")),
            ("commit", json!("abc")),
        ] {
            let mut bad = valid.clone();
            bad[key] = wrong;
            assert!(decode(&bad).is_err(), "{key}");
        }
        for (key, wrong) in [
            ("file", json!("../piton.tar.gz")),
            ("url", json!("https://example.org/alternate")),
            (
                "url",
                json!(format!(
                    "{RELEASE_ROOT}/1.0.0/macos-arm64/piton-1.0.1-macos-arm64-app.tar.gz"
                )),
            ),
            ("kind", json!("installer")),
            ("delivery", json!("github-actions-artifact")),
            ("size", json!(0)),
            ("sha256", json!("1".repeat(63))),
            ("sha256", json!("z".repeat(64))),
        ] {
            let mut bad = valid.clone();
            bad["artifacts"][0][key] = wrong;
            assert!(decode(&bad).is_err(), "{key}");
        }
        for key in ["size", "sha256", "url"] {
            let mut bad = valid.clone();
            bad["artifacts"][0].as_object_mut().unwrap().remove(key);
            assert!(decode(&bad).is_err(), "{key}");
        }
        let mut duplicate = valid.clone();
        duplicate["artifacts"]
            .as_array_mut()
            .unwrap()
            .push(valid["artifacts"][0].clone());
        assert!(decode(&duplicate).is_err());
    }

    // Each expected request is consumed once, in order. Unexpected paths and extra
    // requests fail, including accidental fetches of the legacy release feed.
    async fn serve(
        responses: Vec<(String, String, Vec<u8>)>,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for (path, status, body) in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let len = socket.read(&mut request).await.unwrap();
                assert_eq!(
                    String::from_utf8_lossy(&request[..len]).lines().next(),
                    Some(format!("GET {path} HTTP/1.1").as_str())
                );
                // No Content-Length to exercise streamed size enforcement.
                socket
                    .write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\n\r\n").as_bytes())
                    .await
                    .unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });
        (base, server)
    }

    #[tokio::test]
    async fn desktop_download_fails_closed_and_preserves_previous_bytes() {
        let bytes = b"verified";
        let platform = Platform::MacArm64;
        let file = platform.archive("1.0.1");
        let manifest = parse(
            &serde_json::to_vec(&catalog("1.0.1", bytes)).unwrap(),
            platform,
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join(&file);
        std::fs::write(&target, b"original").unwrap();
        let path = format!("/releases/1.0.1/macos-arm64/{file}");
        for (body, status) in [
            (&b"verifie"[..], "200 OK"),
            (&b"verified!"[..], "200 OK"),
            (&b"modified"[..], "200 OK"),
            (
                &b"verified"[..],
                "302 Found\r\nLocation: http://127.0.0.1:1/redirect",
            ),
        ] {
            let (base, server) = serve(vec![(path.clone(), status.into(), body.to_vec())]).await;
            let err = crate::download_release_file(&base, &manifest, &file, &target)
                .await
                .unwrap_err();
            if status.starts_with("302") {
                assert!(err.to_string().contains("302"), "{err:#}");
            }
            server.await.unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), b"original");
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        let (base, server) = serve(vec![(
            "/channels/stable.json".into(),
            "302 Found\r\nLocation: http://127.0.0.1:1/redirect".into(),
            vec![],
        )])
        .await;
        let err = crate::fetch_latest(&base).await.unwrap_err();
        assert!(err.to_string().contains("302"), "{err:#}");
        server.await.unwrap();
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[tokio::test]
    async fn packaged_mac_discovers_stages_and_installs_1_0_1_over_1_0_0() {
        use std::os::unix::fs::PermissionsExt as _;
        fn bundle(root: &Path, version: &str) -> std::path::PathBuf {
            let app = root.join("Piton.app");
            let bin = app.join("Contents/MacOS");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(app.join("Contents/Info.plist"), plist(version)).unwrap();
            for (name, program) in [("piton", "piton"), ("Piton Engine", "piton-engine")] {
                let script = bin.join(name);
                std::fs::write(&script, format!("#!/bin/sh\necho '{program} {version}'\n"))
                    .unwrap();
                std::fs::set_permissions(script, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            app
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("build");
        bundle(&source, "1.0.1");
        let installed = bundle(&dir.path().join("Applications"), "1.0.0");
        let archive = dir.path().join("app.tar.gz");
        crate::run(
            "/usr/bin/tar",
            &[
                "-czf",
                archive.to_str().unwrap(),
                "-C",
                source.to_str().unwrap(),
                "Piton.app",
            ],
        )
        .unwrap();
        let bytes = std::fs::read(archive).unwrap();
        let mut release = catalog("1.0.1", &bytes);
        let artifacts = release["artifacts"].as_array_mut().unwrap();
        artifacts.retain(|entry| entry["platform"] == "macos-arm64");
        let digest = format!("{:x}", Sha256::digest(b"installer"));
        artifacts.push(json!({
            "platform": "macos-arm64", "kind": "installer", "delivery": "oss",
            "file": "piton-1.0.1-macos-arm64.dmg",
            "url": format!("{RELEASE_ROOT}/1.0.1/macos-arm64/piton-1.0.1-macos-arm64.dmg"),
            "size": 9, "sha256": digest,
        }));
        artifacts.push(json!({
            "platform": "android-arm64", "kind": "installer", "delivery": "github-actions-artifact",
            "file": "piton-1.0.1-android-arm64.apk",
            "url": "https://github.com/dcdyouget/Piton/actions/runs/1/artifacts/1",
            "downloadFormat": "zip", "expiresAt": "2030-01-01T00:00:00Z",
            "size": 9, "sha256": digest,
        }));
        let catalog = serde_json::to_vec(&release).unwrap();
        let (base, server) = serve(vec![
            ("/channels/stable.json".into(), "200 OK".into(), catalog),
            (
                "/releases/1.0.1/macos-arm64/piton-1.0.1-macos-arm64-app.tar.gz".into(),
                "200 OK".into(),
                bytes,
            ),
        ])
        .await;
        let kind = crate::InstallKind::MacApp {
            bundle: installed.clone(),
        };
        let (offer, manifest) = crate::desktop::current_offer_for(&base, &kind, "1.0.0")
            .await
            .unwrap();
        assert_eq!(offer, crate::Offer::Newer);
        let staged = kind
            .stage_desktop(&base, &manifest, &dir.path().join("data"))
            .await
            .unwrap();
        kind.apply_desktop(&staged, false).unwrap();
        assert!(!staged.parent().unwrap().exists());
        assert_eq!(
            crate::bundle_app_version(&installed).as_deref(),
            Some("1.0.1")
        );
        assert_eq!(
            crate::bundle_engine_version(&installed).as_deref(),
            Some("1.0.1")
        );
        assert!(installed.join("Contents/MacOS/Piton Engine").is_file());
        server.await.unwrap();
    }
}
