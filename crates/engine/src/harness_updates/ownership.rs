use std::path::{Path, PathBuf};

use zeron_proto::HarnessId;

const MISE_WRAPPER_MAX_BYTES: u64 = 16 * 1024;

pub(super) fn npm_package(harness: HarnessId, installed: Option<&str>) -> Option<&'static str> {
    match harness {
        HarnessId::ClaudeCode => Some("@anthropic-ai/claude-code"),
        HarnessId::Codex => Some("@openai/codex"),
        HarnessId::Pi => Some("@earendil-works/pi-coding-agent"),
        HarnessId::Opencode => Some(super::opencode_release_package(installed.unwrap_or(""))),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PackageOwner {
    Npm { prefix: PathBuf },
    Pnpm,
    Bun,
    Yarn,
    Volta { volta_home: PathBuf },
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Manual {
    Mise,
    Project,
}

impl Manual {
    pub(super) fn instruction(&self) -> &'static str {
        match self {
            Manual::Mise => {
                "Installed with mise: update it with `mise upgrade` (or change the version mise pins)"
            }
            Manual::Project => {
                "Installed inside a project's node_modules: update it with that project's package \
                 manager"
            }
        }
    }
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn real(path: &Path) -> PathBuf {
    plain(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

pub(super) fn real_target(resolved: &Path) -> PathBuf {
    match zeron_harness::process::npm_shim_target(resolved) {
        Some(target) if target.exists() => real(&target),
        _ => real(resolved),
    }
}

fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

pub(super) fn mise_managed(resolved: &Path) -> bool {
    let real = real(resolved);
    let paths = [slash(resolved), slash(&real)].map(|p| p.to_ascii_lowercase());
    if paths.iter().any(|p| {
        (p.contains("/mise/installs/") && !p.contains("/mise/installs/node/"))
            || p.contains("/mise/shims/")
    }) {
        return true;
    }
    if real
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.trim_end_matches(".exe") == "mise")
    {
        return true;
    }
    is_mise_wrapper(&real)
}

fn is_mise_wrapper(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() || metadata.len() > MISE_WRAPPER_MAX_BYTES {
        return false;
    }
    let Ok(script) = std::fs::read_to_string(path) else {
        return false;
    };
    script.starts_with("#!")
        && script
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|pair| {
                pair[0].rsplit('/').next() == Some("mise") && matches!(pair[1], "x" | "exec")
            })
}

pub(super) fn package_owner(resolved: &Path, package: &str) -> Option<PackageOwner> {
    let real = real_target(resolved);
    let paths = [slash(resolved), slash(&real)];
    let lower: Vec<String> = paths.iter().map(|p| p.to_ascii_lowercase()).collect();
    let any = |needle: &str| lower.iter().any(|p| p.contains(needle));
    let package = package.to_ascii_lowercase();

    if any("/.bun/bin/") || any("/.bun/install/global/node_modules/") {
        return Some(PackageOwner::Bun);
    }
    if [
        "/.local/share/pnpm/",
        "/library/pnpm/",
        "/local/share/pnpm/",
        "/appdata/local/pnpm/",
        "/pnpm/global/",
    ]
    .iter()
    .any(|needle| any(needle))
    {
        return Some(PackageOwner::Pnpm);
    }
    if any("/yarn/global/node_modules/") || any("/yarn/data/global/node_modules/") {
        return Some(PackageOwner::Yarn);
    }
    if let Some(volta_home) = volta_home(resolved, &real, &package) {
        return Some(PackageOwner::Volta { volta_home });
    }
    if let Some(prefix) = npm_prefix(&slash(&real), &package) {
        return Some(PackageOwner::Npm { prefix });
    }
    if any("/node_modules/") {
        return Some(PackageOwner::Project);
    }
    None
}

fn volta_home(resolved: &Path, real: &Path, package: &str) -> Option<PathBuf> {
    let shim = real.file_name()?.to_str()?.trim_end_matches(".exe");
    if shim != "volta-shim" {
        return None;
    }
    let home = resolved.parent()?.parent()?.to_path_buf();
    let mut image = home.join("tools").join("image").join("packages");
    for part in package.split('/') {
        image.push(part);
    }
    image.is_dir().then_some(home)
}

fn npm_prefix(real: &str, package: &str) -> Option<PathBuf> {
    let lower = real.to_ascii_lowercase();
    let segment = if cfg!(windows) {
        format!("/node_modules/{package}/")
    } else {
        format!("/lib/node_modules/{package}/")
    };
    let at = lower.rfind(&segment)?;
    let before = &lower[..at];
    if before.contains("/node_modules/") {
        return None;
    }
    if before.contains("/mise/installs/") && !before.contains("/mise/installs/node/") {
        return None;
    }
    Some(PathBuf::from(if at == 0 { "/" } else { &real[..at] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: &str = "@anthropic-ai/claude-code";

    #[cfg(unix)]
    #[test]
    fn package_managers_are_told_apart_by_where_the_cli_lives() {
        let owner = |path: &str| package_owner(Path::new(path), CLAUDE);
        assert_eq!(
            owner("/opt/homebrew/lib/node_modules/@anthropic-ai/claude-code/cli.js"),
            Some(PackageOwner::Npm {
                prefix: "/opt/homebrew".into()
            })
        );
        assert_eq!(
            owner(
                "/opt/homebrew/Cellar/node/24.1.0/lib/node_modules/@anthropic-ai/claude-code/cli.js"
            ),
            Some(PackageOwner::Npm {
                prefix: "/opt/homebrew/Cellar/node/24.1.0".into()
            })
        );
        assert_eq!(
            owner(
                "/home/u/.local/share/mise/installs/node/22.4.0/lib/node_modules/@anthropic-ai/claude-code/cli.js"
            ),
            Some(PackageOwner::Npm {
                prefix: "/home/u/.local/share/mise/installs/node/22.4.0".into()
            })
        );
        assert_eq!(owner("/home/u/.bun/bin/claude"), Some(PackageOwner::Bun));
        assert_eq!(
            owner("/home/u/.local/share/pnpm/claude"),
            Some(PackageOwner::Pnpm)
        );
        assert_eq!(
            owner("/Users/u/Library/pnpm/claude"),
            Some(PackageOwner::Pnpm)
        );
        assert_eq!(
            owner("/home/u/.config/yarn/global/node_modules/@anthropic-ai/claude-code/cli.js"),
            Some(PackageOwner::Yarn)
        );
        assert_eq!(
            owner(
                "/opt/homebrew/lib/node_modules/some-tool/node_modules/@anthropic-ai/claude-code/cli.js"
            ),
            Some(PackageOwner::Project)
        );
        assert_eq!(
            owner("/work/app/node_modules/.bin/claude"),
            Some(PackageOwner::Project)
        );
        assert_eq!(owner("/home/u/.local/bin/claude"), None);
        assert_eq!(owner("/usr/local/bin/piton-test-no-such-cli"), None);
    }

    #[cfg(unix)]
    #[test]
    fn mise_is_recognised_by_path_binary_and_wrapper() {
        assert!(mise_managed(Path::new(
            "/home/u/.local/share/mise/installs/npm-anthropic-ai-claude-code/2.1.0/bin/claude"
        )));
        assert!(mise_managed(Path::new(
            "/home/u/.local/share/mise/shims/claude"
        )));
        assert!(!mise_managed(Path::new(
            "/home/u/.local/share/mise/installs/node/22.4.0/lib/node_modules/@anthropic-ai/claude-code/cli.js"
        )));
        assert!(!mise_managed(Path::new("/home/u/.local/bin/claude")));

        let dir = tempfile::tempdir().unwrap();
        let wrapper = dir.path().join("claude");
        std::fs::write(
            &wrapper,
            "#!/bin/sh\nexec /usr/local/bin/mise x -- claude \"$@\"\n",
        )
        .unwrap();
        assert!(mise_managed(&wrapper));
        let plain = dir.path().join("codex");
        std::fs::write(
            &plain,
            "#!/bin/sh\nexec node /opt/codex/bin/codex.js \"$@\"\n",
        )
        .unwrap();
        assert!(!mise_managed(&plain));
        let keg = dir.path().join("Cellar/mise/2025.1.0/bin");
        std::fs::create_dir_all(&keg).unwrap();
        std::fs::write(keg.join("mise"), vec![0u8; 64 * 1024]).unwrap();
        let shim = dir.path().join("claude-shim");
        std::os::unix::fs::symlink(keg.join("mise"), &shim).unwrap();
        assert!(mise_managed(&shim));
    }

    #[cfg(unix)]
    #[test]
    fn volta_is_proven_by_the_packages_image() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("volta-shim"), "").unwrap();
        std::os::unix::fs::symlink(bin.join("volta-shim"), bin.join("claude")).unwrap();
        assert_eq!(package_owner(&bin.join("claude"), CLAUDE), None);
        std::fs::create_dir_all(
            home.path()
                .join("tools/image/packages/@anthropic-ai/claude-code"),
        )
        .unwrap();
        assert_eq!(
            package_owner(&bin.join("claude"), CLAUDE),
            Some(PackageOwner::Volta {
                volta_home: home.path().to_path_buf()
            })
        );
    }
}
