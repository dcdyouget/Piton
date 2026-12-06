use std::path::{Path, PathBuf};

use crate::{
    Channel, InstallKind, Offer, app_version, bundle_engine_version, channel, fetch_latest, offer,
};

pub use crate::catalog::STABLE_CATALOG;

const STAGE_PREFIX: &str = ".piton-stage-";

pub(super) fn stage_directory(parent: &Path) -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(&format!("{STAGE_PREFIX}{}-", std::process::id()))
        .tempdir_in(parent)
}

pub(super) fn stage_pid(suffix: &str) -> Option<u32> {
    let (pid, id) = suffix.split_once('-')?;
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    pid.parse()
        .ok()
        .filter(|pid| *pid > 0 && *pid <= i32::MAX as u32)
}

fn stage_owner(directory: &Path) -> Option<u32> {
    stage_pid(
        directory
            .file_name()?
            .to_str()?
            .strip_prefix(STAGE_PREFIX)?,
    )
}

impl InstallKind {
    fn staging_root(&self, data_dir: &Path) -> Option<(PathBuf, &'static str)> {
        match self {
            Self::MacApp { .. } => Some((data_dir.join("updates"), "Piton.app")),
            #[cfg(windows)]
            Self::WindowsPortable { directory } => Some((directory.clone(), "piton.exe")),
            _ => None,
        }
    }

    pub fn discard_staged(&self, staged: &Path, data_dir: &Path) {
        let Some((root, executable)) = self.staging_root(data_dir) else {
            return;
        };
        let Some(directory) = staged.parent() else {
            return;
        };
        if staged.file_name().is_some_and(|name| name == executable)
            && directory.parent() == Some(root.as_path())
            && stage_owner(directory) == Some(std::process::id())
            && !directory.join(".engine-trial").exists()
        {
            let _ = std::fs::remove_dir_all(directory);
        }
    }

    pub(super) fn prune_abandoned_stages(&self, data_dir: &Path) {
        let Some((root, _)) = self.staging_root(data_dir) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if stage_owner(&path).is_some_and(|pid| !crate::transaction::process_running(pid))
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
                && !path.join(".engine-trial").exists()
            {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}

pub async fn current_offer(
    edge_url: &str,
    install: &InstallKind,
) -> anyhow::Result<(Offer, crate::Manifest)> {
    current_offer_for(edge_url, install, app_version()).await
}

pub(crate) async fn current_offer_for(
    edge_url: &str,
    install: &InstallKind,
    running: &str,
) -> anyhow::Result<(Offer, crate::Manifest)> {
    anyhow::ensure!(
        install.supports_desktop_update(),
        "This installation does not support Piton desktop updates"
    );
    let manifest = fetch_latest(edge_url).await?;
    Ok((offer_for_install(&manifest, install, running), manifest))
}

pub(super) fn offer_for_install(
    manifest: &crate::Manifest,
    install: &InstallKind,
    running: &str,
) -> Offer {
    let disk = match install {
        InstallKind::MacApp { bundle } => crate::bundle_app_version(bundle),
        #[cfg(windows)]
        InstallKind::WindowsPortable { directory } => crate::windows::installed_version(directory),
        _ => None,
    };
    let current = disk
        .as_deref()
        .filter(|v| crate::version_newer(v, running))
        .unwrap_or(running);
    let running_engine = match install {
        InstallKind::MacApp { bundle } => bundle_engine_version(bundle),
        _ => None,
    };
    if crate::version_newer(&manifest.version, current) {
        offer(
            manifest,
            current,
            Channel::Stable,
            running_engine.as_deref(),
            channel::macos_version(),
        )
    } else {
        Offer::Current
    }
}

pub async fn stage_offer(
    edge_url: &str,
    data_dir: &Path,
    install: &InstallKind,
) -> anyhow::Result<(String, PathBuf)> {
    if let Some(blocker) = install.desktop_update_blocker() {
        anyhow::bail!("{blocker}");
    }
    let (offer, manifest) = current_offer(edge_url, install).await?;
    match offer {
        Offer::Newer | Offer::Switch => {}
        Offer::Held(why) => anyhow::bail!(why),
        Offer::Current => anyhow::bail!("the release feed no longer offers a newer version"),
    }
    let staged = install.stage_desktop(edge_url, &manifest, data_dir).await?;
    Ok((manifest.version, staged))
}

pub fn choose_channel(data_dir: &Path, beta: bool) -> Result<Channel, String> {
    if beta && let Some(why) = channel::beta_unavailable() {
        return Err(why);
    }
    let chosen = if beta { Channel::Beta } else { Channel::Stable };
    channel::select(data_dir, chosen).map_err(|err| format!("Couldn't save the choice: {err}"))?;
    tracing::info!(channel = chosen.as_str(), "update channel chosen");
    Ok(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_never_offers_a_downgrade_to_a_running_or_installed_app() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("Piton.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            crate::catalog::tests::plist("1.0.1"),
        )
        .unwrap();
        let install = InstallKind::MacApp { bundle: app };
        let release = |version: &str| crate::Manifest {
            version: version.into(),
            ..Default::default()
        };
        assert_eq!(
            offer_for_install(&release("0.3.24"), &install, "1.0.0"),
            Offer::Current
        );
        assert_eq!(
            offer_for_install(&release("1.0.1"), &install, "1.0.0"),
            Offer::Current
        );
        assert_eq!(
            offer_for_install(&release("1.0.2"), &install, "1.0.3"),
            Offer::Current
        );
        assert_eq!(
            offer_for_install(&release("1.0.2"), &install, "1.0.0"),
            Offer::Newer
        );
    }

    #[test]
    fn cleanup_only_discards_its_own_stage_and_skips_live_owners_and_trials() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("updates");
        std::fs::create_dir_all(&root).unwrap();
        let install = InstallKind::MacApp {
            bundle: dir.path().join("Piton.app"),
        };
        let stage = stage_directory(&root).unwrap().keep();
        let abandoned = root.join(format!("{STAGE_PREFIX}2147483647-abandoned"));
        let trial = root.join(format!("{STAGE_PREFIX}2147483647-trial"));
        let unrelated = root.join("other");
        for path in [&abandoned, &trial, &unrelated] {
            std::fs::create_dir(path).unwrap();
        }
        std::fs::write(trial.join(".engine-trial"), "").unwrap();
        install.prune_abandoned_stages(dir.path());
        assert!(!abandoned.exists());
        assert!(trial.is_dir() && unrelated.is_dir() && stage.is_dir());
        install.discard_staged(&stage.join("unexpected"), dir.path());
        install.discard_staged(&stage.join("Piton.app"), &unrelated);
        install.discard_staged(&unrelated.join("Piton.app"), dir.path());
        assert!(unrelated.is_dir() && stage.is_dir());
        install.discard_staged(&stage.join("Piton.app"), dir.path());
        assert!(!stage.exists());
    }

    #[test]
    fn leaving_beta_is_always_allowed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(choose_channel(dir.path(), false), Ok(Channel::Stable));
        assert_eq!(channel::read(dir.path()).channel, Channel::Stable);
    }

    #[test]
    fn beta_needs_an_app_install() {
        let dir = tempfile::tempdir().unwrap();
        let refused = choose_channel(dir.path(), true).unwrap_err();
        assert!(refused.contains("Piton app"), "{refused}");
        assert_eq!(channel::read(dir.path()).channel, Channel::Stable);
    }
}
