//! Private JSON credentials, following the original desktop session-file model.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Error, Result, Secrets, check_key, digest};

#[cfg(windows)]
#[path = "windows_permissions.rs"]
mod windows_permissions;

const DIRECTORY: &str = "link-credentials";

// Deliberately no Debug implementation: diagnostics must never include the key.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Credential {
    key: String,
}

pub(super) struct Files<'a> {
    data_dir: &'a Path,
}

impl<'a> Files<'a> {
    pub(super) fn new(data_dir: &'a Path) -> Self {
        Self { data_dir }
    }

    fn directory(&self, create: bool) -> Result<PathBuf> {
        let path = self.data_dir.join(DIRECTORY);
        if create {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(Error::CredentialStorage),
            }
        }
        let metadata = fs::symlink_metadata(&path).map_err(storage_error)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(Error::CredentialStorage);
        }
        #[cfg(windows)]
        {
            windows_permissions::reject_reparse_point(&metadata)?;
            if create {
                windows_permissions::make_private(&path)?;
            } else {
                windows_permissions::require_private(&path)?;
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if create {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
                    .map_err(|_| Error::CredentialStorage)?;
            } else if metadata.permissions().mode() & 0o077 != 0 {
                return Err(Error::CredentialStorage);
            }
        }
        Ok(path)
    }

    fn path(directory: &Path, account: &str) -> PathBuf {
        directory.join(format!("{}.json", digest(account.as_bytes())))
    }

    fn inspect(path: &Path) -> Result<fs::Metadata> {
        let metadata = fs::symlink_metadata(path).map_err(storage_error)?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(Error::CredentialStorage);
        }
        #[cfg(windows)]
        windows_permissions::reject_reparse_point(&metadata)?;
        Ok(metadata)
    }
}

fn storage_error(error: std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::NotFound {
        Error::MissingKey
    } else {
        Error::CredentialStorage
    }
}

impl Secrets for Files<'_> {
    fn read(&self, account: &str) -> Result<String> {
        let path = Self::path(&self.directory(false)?, account);
        let metadata = Self::inspect(&path)?;
        #[cfg(windows)]
        windows_permissions::require_private(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(Error::CredentialStorage);
            }
        }
        if metadata.len() > 16 * 1024 {
            return Err(Error::CredentialStorage);
        }
        let bytes = fs::read(path).map_err(storage_error)?;
        let credential: Credential =
            serde_json::from_slice(&bytes).map_err(|_| Error::CredentialStorage)?;
        check_key(&credential.key).map_err(|_| Error::CredentialStorage)?;
        Ok(credential.key)
    }

    fn write(&self, account: &str, key: &str) -> Result<()> {
        check_key(key)?;
        let directory = self.directory(true)?;
        let path = Self::path(&directory, account);
        match Self::inspect(&path) {
            Ok(_) | Err(Error::MissingKey) => {}
            Err(error) => return Err(error),
        }
        let temporary = directory.join(format!(".credential-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options
                .open(&temporary)
                .map_err(|_| Error::CredentialStorage)?;
            #[cfg(windows)]
            windows_permissions::make_private(&temporary)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o600))
                    .map_err(|_| Error::CredentialStorage)?;
            }
            serde_json::to_writer(&mut file, &Credential { key: key.into() })
                .map_err(|_| Error::CredentialStorage)?;
            file.write_all(b"\n")
                .map_err(|_| Error::CredentialStorage)?;
            file.sync_all().map_err(|_| Error::CredentialStorage)?;
            drop(file);
            fs::rename(&temporary, &path).map_err(|_| Error::CredentialStorage)
        })();
        let _ = fs::remove_file(temporary);
        result
    }

    fn delete(&self, account: &str) -> Result<()> {
        let directory = match self.directory(false) {
            Ok(path) => path,
            Err(Error::MissingKey) => return Ok(()),
            Err(error) => return Err(error),
        };
        let path = Self::path(&directory, account);
        match Self::inspect(&path) {
            Ok(_) => fs::remove_file(path).map_err(|_| Error::CredentialStorage),
            Err(Error::MissingKey) => Ok(()),
            Err(error) => Err(error),
        }
    }
}
