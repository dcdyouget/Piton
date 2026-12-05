use std::ffi::OsString;
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    resolve_data_dir(|name| std::env::var_os(name))
}

pub fn resolve_data_dir(env: impl FnMut(&str) -> Option<OsString>) -> PathBuf {
    try_resolve_data_dir(env).expect("unsafe Piton data directory")
}

pub fn try_resolve_data_dir(mut env: impl FnMut(&str) -> Option<OsString>) -> std::io::Result<PathBuf> {
    let home = env("HOME").or_else(|| env("USERPROFILE")).map(PathBuf::from);
    let mut dir = resolve_unchecked(&mut env);
    if let Ok(relative) = dir.strip_prefix("~") {
        if let Some(home) = &home { dir = home.join(relative); }
    }
    zeron_launch::validate_data_dir(&dir, home.as_deref())?;
    Ok(dir)
}

fn resolve_unchecked(mut env: impl FnMut(&str) -> Option<OsString>) -> PathBuf {
    if let Some(dir) = env("PITON_DATA_DIR").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    #[cfg(windows)]
    {
        let local = env("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env("USERPROFILE")
                    .filter(|value| !value.is_empty())
                    .map(|home| PathBuf::from(home).join("AppData").join("Local"))
            })
            .expect("LOCALAPPDATA and USERPROFILE not set; set PITON_DATA_DIR");
        local.join("Piton")
    }
    #[cfg(not(windows))]
    {
        let home = PathBuf::from(env("HOME").expect("HOME not set"));
        home.join(if cfg!(debug_assertions) { ".piton-staging" } else { ".piton" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(vars: &[(&str, &str)]) -> PathBuf {
        resolve_data_dir(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.into())
        })
    }

    #[test]
    fn explicit_data_dir_needs_no_home() {
        assert_eq!(
            resolve(&[("PITON_DATA_DIR", "custom data")]),
            PathBuf::from("custom data")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn upstream_roots_and_environment_are_never_used_or_migrated() {
        let home = tempfile::tempdir().unwrap();
        for old in [".zeron", ".zeron-staging", ".comet-native"] {
            std::fs::create_dir(home.path().join(old)).unwrap();
            std::fs::write(home.path().join(old).join("sentinel"), old).unwrap();
        }
        let path = resolve_data_dir(|name| match name {
            "HOME" => Some(home.path().into()),
            "ZERON_DATA_DIR" => Some(home.path().join(".zeron").into()),
            _ => None,
        });
        let expected = if cfg!(debug_assertions) { ".piton-staging" } else { ".piton" };
        assert_eq!(path, home.path().join(expected));
        assert!(!path.exists(), "path resolution must not write or migrate data");
        for old in [".zeron", ".zeron-staging", ".comet-native"] {
            assert_eq!(std::fs::read_to_string(home.path().join(old).join("sentinel")).unwrap(), old);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn explicit_upstream_data_overrides_are_rejected() {
        let home = tempfile::tempdir().unwrap();
        for value in [home.path().join(".zeron"), home.path().join(".zeron-staging/profiles"), home.path().join("custom/../.comet-native"), PathBuf::from("~/.zeron")] {
            let result = try_resolve_data_dir(|name| match name {
                "HOME" => Some(home.path().into()),
                "PITON_DATA_DIR" => Some(value.clone().into()),
                _ => None,
            });
            assert!(result.is_err(), "accepted {}", value.display());
        }
    }

    #[cfg(windows)]
    #[test]
    fn explorer_launch_without_home_uses_local_app_data() {
        assert_eq!(
            resolve(&[("LOCALAPPDATA", r"C:\Users\Test User\AppData\Local")]),
            PathBuf::from(r"C:\Users\Test User\AppData\Local\Piton"),
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_profile_fallback_handles_unicode_and_apostrophes() {
        assert_eq!(
            resolve(&[("USERPROFILE", r"C:\Users\O'Brien 日本語")]),
            PathBuf::from(r"C:\Users\O'Brien 日本語\AppData\Local\Piton"),
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_default_does_not_depend_on_shell_home() {
        assert_eq!(
            resolve(&[("HOME", r"D:\msys-home"), ("LOCALAPPDATA", r"C:\Local")]),
            PathBuf::from(r"C:\Local\Piton"),
        );
    }
}
