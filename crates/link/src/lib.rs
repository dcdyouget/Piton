//! Stable Piton workspace identity and private local link credentials.
//! Never use a bearer as an identity, path component, or diagnostic.
use std::{io::Write, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod file_credentials;

const CONFIG_FILE: &str = "link.json";
const MAX_REPLY_BYTES: usize = 16 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "Enter a server domain or HTTPS origin without a path, credentials, query, or fragment"
    )]
    InvalidEndpoint,
    #[error("Enter a nonempty link key without whitespace (maximum 4096 bytes)")]
    InvalidKey,
    #[error("The server rejected this link key")]
    Rejected,
    #[error("The link server is unavailable")]
    Unavailable,
    #[error("The server returned an invalid or unsupported link identity")]
    InvalidIdentity,
    #[error("The saved link configuration could not be read or written")]
    Configuration,
    #[error("The saved link configuration is invalid; disconnect in Link settings to recover")]
    InvalidConfiguration,
    #[error("The saved link key is missing; enter it again in Link settings")]
    MissingKey,
    #[error(
        "The saved link key could not be read or written; check the Piton data directory permissions"
    )]
    CredentialStorage,
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Identity {
    pub user_id: String,
    pub org_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkConfig {
    pub endpoint: String,
    pub protocol_version: u32,
    pub server_id: String,
    pub space_id: String,
    pub identity: Identity,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reply {
    protocol_version: u32,
    server_id: String,
    space_id: String,
    identity: Identity,
}

fn allow_loopback() -> bool {
    cfg!(debug_assertions) && std::env::var("PITON_LINK_ALLOW_LOOPBACK_HTTP").as_deref() == Ok("1")
}

pub fn normalize_endpoint(input: &str) -> Result<String> {
    normalize(input, allow_loopback())
}

fn normalize(input: &str, loopback_http: bool) -> Result<String> {
    let input = input.trim();
    if input.is_empty() || input.chars().any(char::is_whitespace) || input.contains('\\') {
        return Err(Error::InvalidEndpoint);
    }
    let address = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let authority_tail = address
        .split_once("://")
        .map(|(_, tail)| tail)
        .ok_or(Error::InvalidEndpoint)?;
    if authority_tail.contains('@') {
        return Err(Error::InvalidEndpoint);
    }
    if let Some((_, path)) = authority_tail.split_once('/') {
        if !path.is_empty() {
            return Err(Error::InvalidEndpoint);
        }
    }
    let url = reqwest::Url::parse(&address).map_err(|_| Error::InvalidEndpoint)?;
    let loopback = url
        .host_str()
        .is_some_and(|host| matches!(host, "127.0.0.1" | "[::1]"));
    if (url.scheme() != "https" && !(url.scheme() == "http" && loopback_http && loopback))
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(Error::InvalidEndpoint);
    }
    Ok(url.origin().ascii_serialization())
}

fn check_key(key: &str) -> Result<()> {
    if key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Error::InvalidKey);
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn parse_reply(endpoint: String, bytes: &[u8]) -> Result<LinkConfig> {
    if bytes.len() > MAX_REPLY_BYTES {
        return Err(Error::InvalidIdentity);
    }
    let reply: Reply = serde_json::from_slice(bytes).map_err(|_| Error::InvalidIdentity)?;
    let config = LinkConfig {
        endpoint,
        protocol_version: reply.protocol_version,
        server_id: reply.server_id,
        space_id: reply.space_id,
        identity: reply.identity,
    };
    config.validate()?;
    Ok(config)
}

fn check_status(status: reqwest::StatusCode) -> Result<()> {
    match status.as_u16() {
        200 => Ok(()),
        401 | 403 => Err(Error::Rejected),
        _ => Err(Error::Unavailable),
    }
}

/// Authenticate without following redirects or retaining the key.
pub async fn verify(endpoint: &str, key: &str) -> Result<LinkConfig> {
    verify_at(endpoint, key, allow_loopback()).await
}

async fn verify_at(endpoint: &str, key: &str, loopback_http: bool) -> Result<LinkConfig> {
    let endpoint = normalize(endpoint, loopback_http)?;
    check_key(key)?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| Error::Unavailable)?;
    let mut response = client
        .get(format!("{endpoint}/link/identity"))
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| Error::Unavailable)?;
    check_status(response.status())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
        if bytes.len() + chunk.len() > MAX_REPLY_BYTES {
            return Err(Error::InvalidIdentity);
        }
        bytes.extend_from_slice(&chunk);
    }
    // The test-only HTTP policy is confined to this validation path.
    let reply: Reply = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidIdentity)?;
    let config = LinkConfig {
        endpoint,
        protocol_version: reply.protocol_version,
        server_id: reply.server_id,
        space_id: reply.space_id,
        identity: reply.identity,
    };
    config.validate_with(loopback_http)?;
    Ok(config)
}

/// Call on a worker thread, never on a Tokio async worker or the UI thread.
pub fn verify_blocking(endpoint: &str, key: &str) -> Result<LinkConfig> {
    use std::io::Read;
    let endpoint = normalize_endpoint(endpoint)?;
    check_key(key)?;
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| Error::Unavailable)?;
    let response = client
        .get(format!("{endpoint}/link/identity"))
        .bearer_auth(key)
        .send()
        .map_err(|_| Error::Unavailable)?;
    check_status(response.status())?;
    let mut bytes = Vec::new();
    response
        .take((MAX_REPLY_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Unavailable)?;
    parse_reply(endpoint, &bytes)
}

impl LinkConfig {
    fn validate_with(&self, loopback_http: bool) -> Result<()> {
        if self.protocol_version != 1
            || normalize(&self.endpoint, loopback_http)? != self.endpoint
            || ![
                &self.server_id,
                &self.space_id,
                &self.identity.org_id,
                &self.identity.user_id,
            ]
            .into_iter()
            .all(|id| valid_id(id))
            || self.space_id != self.identity.org_id
        {
            return Err(Error::InvalidIdentity);
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_with(allow_loopback())
    }

    /// The complete stable tuple is serialized before hashing, avoiding delimiter collisions.
    pub fn profile_id(&self) -> String {
        let tuple = (
            &self.endpoint,
            &self.server_id,
            &self.space_id,
            &self.identity.org_id,
            &self.identity.user_id,
        );
        digest(&serde_json::to_vec(&tuple).expect("strings serialize"))
    }

    pub fn load(data_dir: &Path) -> Result<Option<Self>> {
        let bytes = match std::fs::read(data_dir.join(CONFIG_FILE)) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Error::Configuration),
        };
        if bytes.len() > MAX_REPLY_BYTES {
            return Err(Error::InvalidConfiguration);
        }
        let config: Self =
            serde_json::from_slice(&bytes).map_err(|_| Error::InvalidConfiguration)?;
        config.validate().map_err(|_| Error::InvalidConfiguration)?;
        Ok(Some(config))
    }

    /// Save only after verification and after the active engine is safely stopped.
    pub fn save(&self, data_dir: &Path, key: &str) -> Result<()> {
        self.save_with(data_dir, key, &file_credentials::Files::new(data_dir))
    }

    fn account(&self, data_dir: &Path) -> Result<String> {
        let root = std::fs::canonicalize(data_dir).map_err(|_| Error::Configuration)?;
        Ok(format!(
            "v2:{}:{}",
            digest(root.as_os_str().as_encoded_bytes()),
            self.profile_id()
        ))
    }

    fn save_with(&self, data_dir: &Path, key: &str, secrets: &impl Secrets) -> Result<()> {
        self.validate()?;
        check_key(key)?;
        std::fs::create_dir_all(data_dir).map_err(|_| Error::Configuration)?;
        let account = self.account(data_dir)?;
        let previous = match secrets.read(&account) {
            Ok(key) => Some(key),
            Err(Error::MissingKey) => None,
            Err(err) => return Err(err),
        };
        // Stage the non-secret config before touching the credential.
        let path = data_dir.join(CONFIG_FILE);
        let temporary = data_dir.join(format!(".link-{}.tmp", uuid::Uuid::new_v4()));
        let staged = (|| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|_| Error::Configuration)?;
            serde_json::to_writer_pretty(&mut file, self).map_err(|_| Error::Configuration)?;
            file.write_all(b"\n").map_err(|_| Error::Configuration)?;
            file.sync_all().map_err(|_| Error::Configuration)
        })();
        let result = staged.and_then(|()| {
            secrets.write(&account, key)?;
            if std::fs::rename(&temporary, &path).is_err() {
                if let Some(previous) = previous {
                    let _ = secrets.write(&account, &previous);
                } else {
                    let _ = secrets.delete(&account);
                }
                return Err(Error::Configuration);
            }
            Ok(())
        });
        let _ = std::fs::remove_file(temporary);
        result
    }

    pub fn read_key(&self, data_dir: &Path) -> Result<String> {
        let key = file_credentials::Files::new(data_dir).read(&self.account(data_dir)?)?;
        check_key(&key)?;
        Ok(key)
    }
}

/// Remove the saved credential and select Local for the next engine start.
/// Profile contents and the persistent device ID are never changed.
pub fn disconnect(data_dir: &Path) -> Result<()> {
    disconnect_with(data_dir, &file_credentials::Files::new(data_dir))
}

fn disconnect_with(data_dir: &Path, secrets: &impl Secrets) -> Result<()> {
    let saved = match LinkConfig::load(data_dir) {
        Ok(saved) => saved,
        Err(Error::InvalidConfiguration) => {
            // Called only while the engine is stopped and its lock is held by the
            // caller. Preserve malformed metadata for diagnosis, without guessing
            // which credential it might have selected before corruption.
            let archive = data_dir.join(format!("link.invalid.{}.json", uuid::Uuid::new_v4()));
            std::fs::rename(data_dir.join(CONFIG_FILE), archive)
                .map_err(|_| Error::Configuration)?;
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    if let Some(config) = saved {
        let account = config.account(data_dir)?;
        let path = data_dir.join(CONFIG_FILE);
        let tombstone = data_dir.join(format!(".link-disconnected-{}.json", uuid::Uuid::new_v4()));
        // Both paths contain only metadata. Rename before deleting the credential so a
        // file permission failure cannot leave a selected profile without its key.
        std::fs::rename(&path, &tombstone).map_err(|_| Error::Configuration)?;
        if let Err(error) = secrets.delete(&account) {
            std::fs::rename(&tombstone, &path).map_err(|_| Error::Configuration)?;
            return Err(error);
        }
        // Selection and credential removal have committed. A leftover metadata
        // tombstone is harmless and must not report the completed disconnect as failed.
        let _ = std::fs::remove_file(tombstone);
    }
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

trait Secrets {
    fn read(&self, account: &str) -> Result<String>;
    fn write(&self, account: &str, key: &str) -> Result<()>;
    fn delete(&self, account: &str) -> Result<()>;
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::HashMap};

    #[derive(Default)]
    struct Memory(RefCell<HashMap<String, String>>);
    impl Secrets for Memory {
        fn read(&self, account: &str) -> Result<String> {
            self.0
                .borrow()
                .get(account)
                .cloned()
                .ok_or(Error::MissingKey)
        }
        fn write(&self, account: &str, key: &str) -> Result<()> {
            self.0.borrow_mut().insert(account.into(), key.into());
            Ok(())
        }
        fn delete(&self, account: &str) -> Result<()> {
            self.0.borrow_mut().remove(account);
            Ok(())
        }
    }
    fn config() -> LinkConfig {
        LinkConfig {
            endpoint: "https://piton.example".into(),
            protocol_version: 1,
            server_id: "server-1".into(),
            space_id: "space-1".into(),
            identity: Identity {
                org_id: "space-1".into(),
                user_id: "space-user".into(),
            },
        }
    }

    #[test]
    fn endpoint_is_tls_origin_without_secret_channels() {
        assert_eq!(
            normalize(" PITON.EXAMPLE:443/ ", false).unwrap(),
            "https://piton.example"
        );
        for bad in [
            "",
            "http://piton.example",
            "https://user:key@piton.example",
            "https://piton.example/?key=secret",
            "https://piton.example/#secret",
            "https://piton.example/path",
            "https://piton.example\\@evil.example",
            "https://piton.example/a/..",
            "https://piton.example?",
            "https://piton.example#",
        ] {
            assert!(normalize(bad, false).is_err(), "accepted {bad}");
        }
        assert!(normalize("http://127.0.0.1:8787", false).is_err());
        assert!(normalize("http://127.0.0.1:8787", true).is_ok());
        assert!(normalize("http://localhost:8787", true).is_err());
        assert!(normalize("http://example.com:8787", true).is_err());
    }

    #[test]
    fn rotation_keeps_profile_and_config_contains_no_key() {
        let root = tempfile::tempdir().unwrap();
        let secrets = Memory::default();
        let link = config();
        let id = link.profile_id();
        link.save_with(root.path(), "old-secret", &secrets).unwrap();
        link.save_with(root.path(), "rotated-secret", &secrets)
            .unwrap();
        assert_eq!(
            LinkConfig::load(root.path()).unwrap().unwrap().profile_id(),
            id
        );
        let bytes = std::fs::read_to_string(root.path().join(CONFIG_FILE)).unwrap();
        assert!(!bytes.contains("secret"));
        assert_eq!(
            secrets.read(&link.account(root.path()).unwrap()).unwrap(),
            "rotated-secret"
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn servers_spaces_users_and_data_roots_are_isolated() {
        let original = config();
        let mut endpoint = original.clone();
        endpoint.endpoint = "https://other.example".into();
        let mut server = original.clone();
        server.server_id = "server-2".into();
        let mut space = original.clone();
        space.space_id = "space-2".into();
        space.identity.org_id = "space-2".into();
        let mut user = original.clone();
        user.identity.user_id = "other-user".into();
        for other in [endpoint, server, space, user] {
            assert_ne!(original.profile_id(), other.profile_id());
        }
        let prod = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir().unwrap();
        assert_ne!(
            original.account(prod.path()).unwrap(),
            original.account(staging.path()).unwrap()
        );
    }

    #[test]
    fn malformed_config_fails_closed_and_secret_failure_does_not_select_profile() {
        let root = tempfile::tempdir().unwrap();
        assert!(LinkConfig::load(root.path()).unwrap().is_none());
        std::fs::write(root.path().join(CONFIG_FILE), "{}").unwrap();
        assert!(LinkConfig::load(root.path()).is_err());
        struct Denied;
        impl Secrets for Denied {
            fn read(&self, _: &str) -> Result<String> {
                Err(Error::MissingKey)
            }
            fn write(&self, _: &str, _: &str) -> Result<()> {
                Err(Error::CredentialStorage)
            }
            fn delete(&self, _: &str) -> Result<()> {
                Err(Error::CredentialStorage)
            }
        }
        assert!(config().save_with(root.path(), "secret", &Denied).is_err());
        assert_eq!(
            std::fs::read_to_string(root.path().join(CONFIG_FILE)).unwrap(),
            "{}"
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn disconnect_archives_only_invalid_content_and_never_guesses_a_credential() {
        struct Untouched;
        impl Secrets for Untouched {
            fn read(&self, _: &str) -> Result<String> {
                panic!("must not read unknown credential")
            }
            fn write(&self, _: &str, _: &str) -> Result<()> {
                panic!("must not write unknown credential")
            }
            fn delete(&self, _: &str) -> Result<()> {
                panic!("must not delete unknown credential")
            }
        }
        for malformed in [
            "broken json",
            r#"{"endpoint":"http://example.com","protocolVersion":1,"serverId":"s","spaceId":"o","identity":{"orgId":"o","userId":"u"}}"#,
        ] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join(CONFIG_FILE), malformed).unwrap();
            assert!(matches!(
                LinkConfig::load(root.path()),
                Err(Error::InvalidConfiguration)
            ));
            disconnect_with(root.path(), &Untouched).unwrap();
            assert!(LinkConfig::load(root.path()).unwrap().is_none());
            let archive = std::fs::read_dir(root.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            assert!(
                archive
                    .file_name()
                    .to_str()
                    .unwrap()
                    .starts_with("link.invalid.")
            );
            assert_eq!(std::fs::read_to_string(archive.path()).unwrap(), malformed);
        }
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(CONFIG_FILE)).unwrap();
        // A read I/O error must never be mistaken for malformed JSON.
        assert!(matches!(
            disconnect_with(root.path(), &Untouched),
            Err(Error::Configuration)
        ));
        assert!(root.path().join(CONFIG_FILE).is_dir());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn disconnect_rolls_back_selection_if_credential_deletion_fails() {
        let root = tempfile::tempdir().unwrap();
        let memory = Memory::default();
        let link = config();
        link.save_with(root.path(), "test-key", &memory).unwrap();
        struct Denied;
        impl Secrets for Denied {
            fn read(&self, _: &str) -> Result<String> {
                Err(Error::CredentialStorage)
            }
            fn write(&self, _: &str, _: &str) -> Result<()> {
                Err(Error::CredentialStorage)
            }
            fn delete(&self, _: &str) -> Result<()> {
                Err(Error::CredentialStorage)
            }
        }
        assert!(disconnect_with(root.path(), &Denied).is_err());
        assert_eq!(LinkConfig::load(root.path()).unwrap(), Some(link.clone()));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
        disconnect_with(root.path(), &memory).unwrap();
        assert!(LinkConfig::load(root.path()).unwrap().is_none());
        assert!(memory.0.borrow().is_empty());
    }

    #[test]
    fn invalid_identity_or_key_never_appears_in_errors() {
        let mut link = config();
        link.server_id = "../../secret".into();
        assert!(link.validate().is_err());
        let mut link = config();
        link.protocol_version = 99;
        assert!(link.validate().is_err());
        for secret in ["secret\r\nAuthorization: malicious", "secret value", ""] {
            assert!(check_key(secret).is_err());
        }
        assert!(!format!("{}", Error::Rejected).contains("secret"));
    }

    #[test]
    fn private_file_survives_reload_rotation_and_disconnect() {
        let root = tempfile::tempdir().unwrap();
        let link = config();
        let profile = link.profile_id();
        let local = root.path().join("profiles/local");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("sentinel"), b"local history").unwrap();
        link.save(root.path(), "first-key").unwrap();
        let reloaded = LinkConfig::load(root.path()).unwrap().unwrap();
        assert!(reloaded.read_key(root.path()).unwrap() == "first-key");
        let directory = root.path().join("link-credentials");
        let files: Vec<_> = std::fs::read_dir(&directory).unwrap().collect();
        assert_eq!(files.len(), 1);
        let path = files[0].as_ref().unwrap().path();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&directory).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // JSON escaping must not make the maximum accepted key unreadable.
        let escaped = "\\\"".repeat(2048);
        reloaded.save(root.path(), &escaped).unwrap();
        assert!(reloaded.read_key(root.path()).unwrap() == escaped);
        assert_eq!(
            LinkConfig::load(root.path()).unwrap().unwrap().profile_id(),
            profile
        );
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        assert!(
            !std::fs::read_to_string(root.path().join(CONFIG_FILE))
                .unwrap()
                .contains("first-key")
        );
        disconnect(root.path()).unwrap();
        assert!(LinkConfig::load(root.path()).unwrap().is_none());
        assert_eq!(std::fs::read_dir(directory).unwrap().count(), 0);
        assert!(matches!(
            reloaded.read_key(root.path()),
            Err(Error::MissingKey)
        ));
        assert_eq!(
            std::fs::read(local.join("sentinel")).unwrap(),
            b"local history"
        );
    }

    #[test]
    fn private_files_separate_roots_and_links_and_rollback_failed_selection() {
        let root = tempfile::tempdir().unwrap();
        let other_root = tempfile::tempdir().unwrap();
        let first = config();
        let mut second = first.clone();
        second.endpoint = "https://other.example".into();
        first.save(root.path(), "first-key").unwrap();
        second.save(root.path(), "second-key").unwrap();
        first.save(other_root.path(), "another-root-key").unwrap();
        assert!(first.read_key(root.path()).unwrap() == "first-key");
        assert!(second.read_key(root.path()).unwrap() == "second-key");
        assert!(first.read_key(other_root.path()).unwrap() == "another-root-key");
        assert!(matches!(
            second.read_key(other_root.path()),
            Err(Error::MissingKey)
        ));
        disconnect(root.path()).unwrap();
        assert!(matches!(
            second.read_key(root.path()),
            Err(Error::MissingKey)
        ));
        assert!(first.read_key(root.path()).unwrap() == "first-key");
        // Force metadata commit to fail after writing the rotated credential.
        std::fs::create_dir(root.path().join(CONFIG_FILE)).unwrap();
        assert!(matches!(
            first.save(root.path(), "uncommitted-key"),
            Err(Error::Configuration)
        ));
        assert!(first.read_key(root.path()).unwrap() == "first-key");
        assert_eq!(
            std::fs::read_dir(root.path().join("link-credentials"))
                .unwrap()
                .count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn private_files_reject_symlink_directories_and_entries() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = config();
        let directory = root.path().join("link-credentials");
        symlink(outside.path(), &directory).unwrap();
        assert!(matches!(
            link.save(root.path(), "test-key"),
            Err(Error::CredentialStorage)
        ));
        assert!(LinkConfig::load(root.path()).unwrap().is_none());
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
        std::fs::remove_file(&directory).unwrap();
        link.save(root.path(), "first-key").unwrap();
        let path = std::fs::read_dir(&directory)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let sentinel = outside.path().join("sentinel");
        std::fs::write(&sentinel, b"do not touch").unwrap();
        std::fs::remove_file(&path).unwrap();
        symlink(&sentinel, &path).unwrap();
        assert!(matches!(
            link.read_key(root.path()),
            Err(Error::CredentialStorage)
        ));
        assert!(matches!(
            link.save(root.path(), "new-key"),
            Err(Error::CredentialStorage)
        ));
        assert!(matches!(
            disconnect(root.path()),
            Err(Error::CredentialStorage)
        ));
        assert_eq!(LinkConfig::load(root.path()).unwrap(), Some(link));
        assert_eq!(std::fs::read(sentinel).unwrap(), b"do not touch");
    }

    async fn server(status: u16, body: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let request = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = vec![0; 8192];
            let n = socket.read(&mut bytes).await.unwrap();
            let response = format!(
                "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nContent-Type: application/json\r\nLocation: http://127.0.0.1:1/stolen\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            String::from_utf8(bytes[..n].to_vec()).unwrap()
        });
        (address, request)
    }

    #[tokio::test]
    async fn verifies_bearer_and_stable_server_identity() {
        let (url, request) = server(200, r#"{"protocolVersion":1,"serverId":"server-1","spaceId":"space-1","identity":{"userId":"space-user","orgId":"space-1"}}"#).await;
        let link = verify_at(&url, "test-random-key", true).await.unwrap();
        assert_eq!(link.server_id, "server-1");
        let request = request.await.unwrap();
        assert!(request.starts_with("GET /link/identity HTTP/1.1\r\n"));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer test-random-key\r\n")
        );
        assert!(!request.lines().next().unwrap().contains("test-random-key"));
    }

    #[tokio::test]
    async fn rejects_invalid_revoked_keys_and_redirects_without_echoing_server_body() {
        for status in [401, 403, 302, 500] {
            let (url, request) = server(status, "secret-reflected-by-server").await;
            let error = verify_at(&url, "secret-reflected-by-server", true)
                .await
                .unwrap_err();
            assert!(!error.to_string().contains("secret"));
            if status == 401 || status == 403 {
                assert!(matches!(error, Error::Rejected));
            } else {
                assert!(matches!(error, Error::Unavailable));
            }
            request.await.unwrap();
        }
    }
}
