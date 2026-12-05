use std::path::{Component, Path, PathBuf};
use std::{fs, io};

const UPSTREAM_ROOTS: &[&str] = &[".zeron", ".zeron-staging", ".comet-native"];

pub fn validate_ipc_port(port: u16) -> io::Result<()> {
    if matches!(port, 27654 | 27655 | 27871) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Piton refuses an IPC port reserved for Zeron; use 28654 (release), 28871 (staging), or another port",
        ));
    }
    Ok(())
}

// Resolve existing symlinks before processing `..`, including dangling links.
// No directories, token files, or lock files are created/opened by this check.
fn resolved(path: &Path, depth: usize) -> io::Result<PathBuf> {
    if depth > 40 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "too many data directory symlinks",
        ));
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut result = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            other => {
                result.push(other.as_os_str());
                match fs::symlink_metadata(&result) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        let target = fs::read_link(&result)?;
                        let target = if target.is_absolute() {
                            target
                        } else {
                            result.parent().unwrap_or(Path::new("/")).join(target)
                        };
                        result = resolved(&target, depth + 1)?;
                    }
                    Ok(_) => {
                        result = fs::canonicalize(&result)?;
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(result)
}

#[cfg(unix)]
fn system_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut found = std::ptr::null_mut();
    let mut buffer = vec![0u8; 65536];
    unsafe {
        if libc::getpwuid_r(
            libc::getuid(),
            entry.as_mut_ptr(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut found,
        ) != 0
            || found.is_null()
        {
            return None;
        }
        let entry = entry.assume_init();
        if entry.pw_dir.is_null() {
            return None;
        }
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(
            std::ffi::CStr::from_ptr(entry.pw_dir).to_bytes(),
        )))
    }
}

#[cfg(not(unix))]
fn system_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

pub fn validate_data_dir(path: &Path, home: Option<&Path>) -> io::Result<()> {
    let native_home = system_home();
    let path = if let Ok(relative) = path.strip_prefix("~") {
        home.or(native_home.as_deref())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "HOME is unavailable"))?
            .join(relative)
    } else {
        path.to_path_buf()
    };
    let target = resolved(&path, 0)?;
    for home in home.into_iter().chain(native_home.as_deref()) {
        // Default macOS volumes are case-insensitive, including when the old
        // directory has not been created yet. Protect its spelling variants too.
        if cfg!(target_os = "macos") {
            let home = resolved(home, 0)?;
            if target
                .strip_prefix(&home)
                .ok()
                .and_then(|p| p.components().next())
                .and_then(|p| p.as_os_str().to_str())
                .is_some_and(|part| {
                    UPSTREAM_ROOTS
                        .iter()
                        .any(|name| part.eq_ignore_ascii_case(name))
                })
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Piton refuses to use a Zeron data directory (including case aliases)",
                ));
            }
        }
        for name in UPSTREAM_ROOTS {
            let protected = resolved(&home.join(name), 0)?;
            if target.starts_with(&protected) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Piton refuses to use a Zeron data directory (including aliases and child directories); choose a separate Piton data directory",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_roots_and_children_are_refused_but_unrelated_projects_are_allowed() {
        let home = tempfile::tempdir().unwrap();
        for root in UPSTREAM_ROOTS {
            assert!(validate_data_dir(&home.path().join(root), Some(home.path())).is_err());
            assert!(
                validate_data_dir(
                    &home.path().join(root).join("profiles/local"),
                    Some(home.path())
                )
                .is_err()
            );
            assert!(
                validate_data_dir(&home.path().join("new/../").join(root), Some(home.path()))
                    .is_err()
            );
        }
        if cfg!(target_os = "macos") {
            assert!(
                validate_data_dir(&home.path().join(".ZERON/child"), Some(home.path())).is_err()
            );
        }
        assert!(validate_data_dir(&home.path().join("Projects/Zeron"), Some(home.path())).is_ok());
        assert!(validate_data_dir(&home.path().join(".piton-staging"), Some(home.path())).is_ok());
        for port in [27654, 27655, 27871] {
            assert!(validate_ipc_port(port).is_err());
        }
        for port in [28654, 28871, 30001] {
            assert!(validate_ipc_port(port).is_ok());
        }
    }

    #[cfg(unix)]
    #[test]
    fn aliases_and_symlink_parent_traversal_cannot_reach_upstream_data() {
        use std::os::unix::fs::symlink;
        let home = tempfile::tempdir().unwrap();
        let old = home.path().join(".zeron");
        fs::create_dir_all(old.join("child")).unwrap();
        fs::write(old.join("sentinel"), "unchanged").unwrap();
        let alias = home.path().join("alias");
        symlink(&old, &alias).unwrap();
        assert!(validate_data_dir(&alias.join("child/.."), Some(home.path())).is_err());
        assert!(validate_data_dir(&alias.join("not-created"), Some(home.path())).is_err());
        let dangling = home.path().join("dangling");
        symlink(home.path().join(".comet-native/not-created"), &dangling).unwrap();
        assert!(validate_data_dir(&dangling, Some(home.path())).is_err());
        assert_eq!(
            fs::read_to_string(old.join("sentinel")).unwrap(),
            "unchanged"
        );
    }
}
