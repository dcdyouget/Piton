use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use zeron_harness::process::{Command, Stdio};

use zeron_proto::{
    HarnessId, HarnessInstallSource, HarnessUpdateFailure, HarnessUpdateFailureKind,
    HarnessUpdatePhase, HarnessUpdatePolicy, HarnessUpdateStatus,
};

use crate::now_ms;
use crate::registry::HarnessRegistry;

const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_JITTER: u64 = 30 * 60;
const FIRST_RETRY: Duration = Duration::from_secs(5 * 60);
mod compatibility;
mod ownership;

const COMPATIBILITY_REFRESH: Duration = Duration::from_secs(60 * 60);
const COMPATIBILITY_CACHE: &str = "harness-compatibility.json";

const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
const PROMPT_STALL: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
const NONINTERACTIVE_ENV: &[(&str, &str)] = &[
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GCM_INTERACTIVE", "never"),
    ("NONINTERACTIVE", "1"),
    ("npm_config_yes", "true"),
    ("AGY_CLI_DISABLE_AUTO_UPDATE", "1"),
    ("MUSE_NO_AUTO_UPDATE", "1"),
];
const BINARY_WATCH_INTERVAL: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Preferences {
    policies: HashMap<HarnessId, HarnessUpdatePolicy>,
    dismissed_versions: HashMap<HarnessId, String>,
}

#[derive(Clone, Copy)]
enum LatestSource {
    AntigravityAcp,
    Claude,
    Npm(&'static str),
    Opencode,
    Github {
        repository: &'static str,
        tag_prefix: &'static str,
    },
    Command(&'static [&'static str]),
    Hermes,
    Muse,
    Registry,
    Cursor,
    Manual,
}

const MUSE_CHANNELS: &[&str] = &["muse-stable", "muse-canary"];

enum UpdateCheck {
    Version(String),
    Available,
    Current,
    Manual,
}

struct ProviderSpec {
    version_args: &'static [&'static str],
    latest: LatestSource,
    manual_command: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HomebrewPackage {
    brew: PathBuf,
    cask: bool,
    token: String,
    tap: Option<String>,
}

impl HomebrewPackage {
    fn is_node_runtime(&self) -> bool {
        self.token == "node" || self.token.starts_with("node@")
    }

    fn name(&self) -> String {
        match &self.tap {
            Some(tap) => format!("{tap}/{}", self.token),
            None => self.token.clone(),
        }
    }

    fn upgrade_command(&self) -> String {
        if self.cask {
            format!("brew upgrade --cask {}", self.name())
        } else {
            format!("brew upgrade --formula {}", self.name())
        }
    }
}

fn homebrew_tap(receipt: &Path) -> Option<String> {
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(receipt).ok()?).ok()?;
    let tap = json.pointer("/source/tap")?.as_str()?;
    let mut parts = tap.split('/');
    let valid = matches!((parts.next(), parts.next(), parts.next()), (Some(user), Some(repo), None)
        if homebrew_token_ok(user) && homebrew_token_ok(repo));
    (valid && !matches!(tap, "homebrew/core" | "homebrew/cask")).then(|| tap.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BinaryFingerprint {
    path: PathBuf,
    modified: Option<std::time::SystemTime>,
    len: u64,
}

impl BinaryFingerprint {
    fn of(executable: &Path) -> Option<Self> {
        let path = std::fs::canonicalize(executable).ok()?;
        let metadata = path.metadata().ok()?;
        Some(Self {
            path,
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }
}

fn provider(id: HarnessId) -> ProviderSpec {
    match id {
        HarnessId::ClaudeCode => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Claude,
            manual_command: "claude update",
        },
        HarnessId::Codex => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Github {
                repository: "openai/codex",
                tag_prefix: "rust-v",
            },
            manual_command: "Update Codex with its original installer or package manager",
        },
        HarnessId::Cursor => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Cursor,
            manual_command: "cursor-agent update",
        },
        HarnessId::Grok => ProviderSpec {
            version_args: &["version"],
            latest: LatestSource::Command(&["update", "--check"]),
            manual_command: "grok update",
        },
        HarnessId::Fx => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Manual,
            manual_command: "curl -fsSL https://fx.sh/setup.sh | bash",
        },
        HarnessId::Hermes => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Hermes,
            manual_command: "hermes update",
        },
        HarnessId::Pi => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Npm("@earendil-works/pi-coding-agent"),
            manual_command: "pi update --self",
        },
        HarnessId::Opencode => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Opencode,
            manual_command: "opencode upgrade",
        },
        HarnessId::Devin => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Manual,
            manual_command: "devin --version",
        },
        HarnessId::Antigravity => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::AntigravityAcp,
            manual_command: "agy update",
        },
        HarnessId::Muse => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Muse,
            manual_command: "curl -fsSL https://dev.meta.ai/install.sh | bash",
        },
        HarnessId::Registry(_) => ProviderSpec {
            version_args: &[],
            latest: LatestSource::Registry,
            manual_command: "",
        },
        HarnessId::Mock => ProviderSpec {
            version_args: &["--version"],
            latest: LatestSource::Manual,
            manual_command: "",
        },
    }
}

fn manual_update_command(harness: HarnessId, executable: &Path) -> Option<String> {
    if ownership::mise_managed(executable) {
        return Some(ownership::Manual::Mise.instruction().into());
    }
    if ownership::npm_package(harness, None)
        .and_then(|package| ownership::package_owner(executable, package))
        == Some(ownership::PackageOwner::Project)
    {
        return Some(ownership::Manual::Project.instruction().into());
    }
    if harness == HarnessId::Antigravity
        && zeron_harness::acp::is_managed_antigravity_server(executable)
    {
        return Some(
            "Update the configured Antigravity ACP server with its original installer".into(),
        );
    }
    if let Some(package) = homebrew_package(executable).filter(|package| !package.is_node_runtime())
    {
        return Some(package.upgrade_command());
    }
    if let Some(id) = winget_package(executable) {
        return Some(format!("winget upgrade --id {id} --exact"));
    }
    if let Some(app) = scoop_app(executable) {
        return Some(app.command());
    }
    if let Some(package) = chocolatey_package(harness, executable) {
        return Some(format!("choco upgrade {package} -y"));
    }
    if system_package_path(executable) {
        return Some(SYSTEM_PACKAGE.into());
    }
    Some(
        claude_package_manager_command_for(harness, executable)
            .unwrap_or_else(|| provider(harness).manual_command.to_string()),
    )
    .filter(|command| !command.is_empty())
}

async fn manual_command_for(harness: HarnessId, executable: &Path) -> Option<String> {
    if system_package_path(executable)
        && let Some(command) = system_package_command(executable).await
    {
        return Some(command);
    }
    manual_update_command(harness, executable)
}

struct CompatibilityState {
    published: compatibility::Feed,
    built_in: compatibility::Feed,
    url: Option<String>,
    fetched_at: Option<std::time::Instant>,
}

impl CompatibilityState {
    fn verdict(
        &self,
        harness: HarnessId,
        version: &str,
    ) -> Option<zeron_proto::HarnessCompatibility> {
        self.published
            .verdict(harness, version)
            .or_else(|| self.built_in.verdict(harness, version))
    }
}

struct Inner {
    registry: Arc<HarnessRegistry>,
    order: Mutex<Vec<HarnessId>>,
    prefs_path: PathBuf,
    prefs: Mutex<Preferences>,
    statuses: Mutex<HashMap<HarnessId, HarnessUpdateStatus>>,
    status_tx: watch::Sender<Vec<HarnessUpdateStatus>>,
    operation_gates: Mutex<HashMap<HarnessId, Arc<tokio::sync::Mutex<()>>>>,
    checked_binaries: Mutex<HashMap<HarnessId, BinaryFingerprint>>,
    compatibility: Mutex<CompatibilityState>,
    compatibility_refresh: tokio::sync::Mutex<()>,
    data_dir: PathBuf,
    check_slots: tokio::sync::Semaphore,
    shutdown: CancellationToken,
    worker: Mutex<Option<tokio::task::JoinHandle<()>>>,
    client: reqwest::Client,
}

#[derive(Clone)]
pub struct HarnessUpdateCoordinator {
    inner: Arc<Inner>,
}

impl HarnessUpdateCoordinator {
    pub fn new(data_dir: &Path, registry: Arc<HarnessRegistry>) -> Self {
        let prefs_path = data_dir.join("harness-update-prefs.json");
        let prefs: Preferences = std::fs::read_to_string(&prefs_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let order: Vec<_> = registry
            .descriptors()
            .into_iter()
            .filter(|descriptor| {
                descriptor.id != HarnessId::Mock
                    && descriptor
                        .id
                        .registry()
                        .is_none_or(crate::acp_registry::from_registry)
            })
            .map(|descriptor| descriptor.id)
            .collect();
        let enabled = registry.enabled_set();
        let statuses: HashMap<_, _> = order
            .iter()
            .copied()
            .map(|harness| {
                let policy = prefs.policies.get(&harness).copied().unwrap_or_default();
                let phase = if enabled.contains(&harness) && policy != HarnessUpdatePolicy::Off {
                    HarnessUpdatePhase::Checking
                } else {
                    HarnessUpdatePhase::Dormant
                };
                (
                    harness,
                    HarnessUpdateStatus {
                        harness,
                        installed_version: None,
                        latest_version: None,
                        channel: Some("stable".into()),
                        source: HarnessInstallSource::Unknown,
                        policy,
                        phase,
                        progress: None,
                        checked_at: None,
                        error: None,
                        can_apply: false,
                        manual_command: Some(provider(harness).manual_command.to_string())
                            .filter(|command| !command.is_empty()),
                        wait_reason: None,
                        compatibility: None,
                        held_back: None,
                    },
                )
            })
            .collect();
        let initial = ordered_snapshot(&order, &statuses);
        let (status_tx, _) = watch::channel(initial);
        Self {
            inner: Arc::new(Inner {
                registry,
                order: Mutex::new(order),
                prefs_path,
                prefs: Mutex::new(prefs),
                statuses: Mutex::new(statuses),
                status_tx,
                operation_gates: Mutex::new(HashMap::new()),
                checked_binaries: Mutex::new(HashMap::new()),
                compatibility: Mutex::new(CompatibilityState {
                    published: std::fs::read_to_string(data_dir.join(COMPATIBILITY_CACHE))
                        .ok()
                        .and_then(|json| compatibility::Feed::parse(&json).ok())
                        .unwrap_or_default(),
                    built_in: compatibility::Feed::built_in(),
                    url: None,
                    fetched_at: None,
                }),
                compatibility_refresh: tokio::sync::Mutex::new(()),
                data_dir: data_dir.to_path_buf(),
                check_slots: tokio::sync::Semaphore::new(2),
                shutdown: CancellationToken::new(),
                worker: Mutex::new(None),
                client: reqwest::Client::builder()
                    .user_agent(concat!("piton/", env!("CARGO_PKG_VERSION")))
                    .timeout(COMMAND_TIMEOUT)
                    .build()
                    .unwrap_or_default(),
            }),
        }
    }

    pub fn start(&self) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let mut worker = lock(&self.inner.worker);
        if worker.is_some() {
            return;
        }
        let coordinator = self.clone();
        let settle = crate::runner::is_cloud_platform().then_some(crate::runner::CLOUD_BOOT_SETTLE);
        *worker = Some(tokio::spawn(async move {
            if let Some(settle) = settle {
                tokio::select! {
                    _ = coordinator.inner.shutdown.cancelled() => return,
                    _ = tokio::time::sleep(settle) => {}
                }
            }
            let mut retry = FIRST_RETRY;
            'checks: loop {
                let snapshot = tokio::select! {
                    _ = coordinator.inner.shutdown.cancelled() => break,
                    snapshot = coordinator.check_all() => snapshot,
                };
                let failed = snapshot
                    .iter()
                    .any(|status| status.phase == HarnessUpdatePhase::Failed);
                let delay = if failed {
                    let current = retry;
                    retry = (retry * 2).min(CHECK_INTERVAL);
                    current
                } else {
                    retry = FIRST_RETRY;
                    let jitter = (now_ms().unsigned_abs() % MAX_JITTER) + 1;
                    CHECK_INTERVAL + Duration::from_secs(jitter)
                };
                let next_check = tokio::time::Instant::now() + delay;
                loop {
                    let tick =
                        (tokio::time::Instant::now() + BINARY_WATCH_INTERVAL).min(next_check);
                    tokio::select! {
                        _ = coordinator.inner.shutdown.cancelled() => break 'checks,
                        _ = tokio::time::sleep_until(tick) => {}
                    }
                    if tokio::time::Instant::now() >= next_check {
                        break;
                    }
                    tokio::select! {
                        _ = coordinator.inner.shutdown.cancelled() => break 'checks,
                        _ = coordinator.recheck_changed_binaries() => {}
                    }
                }
            }
        }));
    }

    pub fn recheck_changed_binaries_soon(&self) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let coordinator = self.clone();
        tokio::spawn(async move { coordinator.recheck_changed_binaries().await });
    }

    pub async fn recheck_changed_binaries(&self) {
        let coordinator = self.clone();
        let changed = tokio::task::spawn_blocking(move || coordinator.changed_binaries())
            .await
            .unwrap_or_default();
        for harness in changed {
            tracing::info!(?harness, "agent CLI changed on disk; checking for updates");
            let _ = self.check_one(harness).await;
        }
    }

    fn changed_binaries(&self) -> Vec<HarnessId> {
        let enabled = self.inner.registry.enabled_set();
        enabled
            .into_iter()
            .filter(|harness| {
                self.order().contains(harness)
                    && self.policy(*harness) != HarnessUpdatePolicy::Off
                    && self.status(*harness).phase != HarnessUpdatePhase::Checking
            })
            .filter(|harness| {
                let Some(last) = lock(&self.inner.checked_binaries).get(harness).cloned() else {
                    return false;
                };
                self.executable(*harness)
                    .ok()
                    .and_then(|executable| BinaryFingerprint::of(&executable))
                    .is_some_and(|now| now != last)
            })
            .collect()
    }

    fn order(&self) -> Vec<HarnessId> {
        lock(&self.inner.order).clone()
    }

    pub fn track(&self, harness: HarnessId) {
        let added = {
            let mut order = lock(&self.inner.order);
            let added = !order.contains(&harness);
            if added {
                order.push(harness);
            }
            added
        };
        if added {
            let enabled = self.inner.registry.enabled_set().contains(&harness);
            self.mutate(harness, |status| {
                status.phase = if enabled && status.policy != HarnessUpdatePolicy::Off {
                    HarnessUpdatePhase::Checking
                } else {
                    HarnessUpdatePhase::Dormant
                };
            });
        }
        if tokio::runtime::Handle::try_current().is_ok() {
            let coordinator = self.clone();
            tokio::spawn(async move {
                let _ = coordinator.check_one(harness).await;
            });
        }
    }

    pub fn untrack(&self, harness: HarnessId) {
        lock(&self.inner.order).retain(|h| *h != harness);
        let snapshot = {
            let mut statuses = lock(&self.inner.statuses);
            statuses.remove(&harness);
            ordered_snapshot(&lock(&self.inner.order), &statuses)
        };
        self.inner.status_tx.send_replace(snapshot);
    }

    pub fn watch(&self) -> watch::Receiver<Vec<HarnessUpdateStatus>> {
        self.inner.status_tx.subscribe()
    }

    pub fn snapshot(&self) -> Vec<HarnessUpdateStatus> {
        let order = self.order();
        ordered_snapshot(&order, &lock(&self.inner.statuses))
    }

    pub async fn check_all(&self) -> Vec<HarnessUpdateStatus> {
        let enabled = self.inner.registry.enabled_set();
        for id in &self.order() {
            let policy = self.policy(*id);
            if !enabled.contains(id) || policy == HarnessUpdatePolicy::Off {
                self.mutate(*id, |status| {
                    status.phase = HarnessUpdatePhase::Dormant;
                    status.progress = None;
                    status.error = None;
                });
            }
        }
        futures::stream::iter(enabled)
            .filter(|id| futures::future::ready(self.policy(*id) != HarnessUpdatePolicy::Off))
            .map(|id| {
                let coordinator = self.clone();
                async move { coordinator.check_one(id).await }
            })
            .buffer_unordered(2)
            .collect::<Vec<_>>()
            .await;

        self.snapshot()
    }

    pub fn set_compatibility_feed(&self, url: String) {
        let mut state = lock(&self.inner.compatibility);
        if state.url.as_deref() != Some(url.as_str()) {
            state.url = Some(url);
            state.fetched_at = None;
        }
    }

    async fn refresh_compatibility(&self) {
        let _refreshing = self.inner.compatibility_refresh.lock().await;
        let url = {
            let state = lock(&self.inner.compatibility);
            match (&state.url, state.fetched_at) {
                (Some(url), at) if at.is_none_or(|at| at.elapsed() >= COMPATIBILITY_REFRESH) => {
                    url.clone()
                }
                _ => return,
            }
        };
        let feed = match self.inner.client.get(&url).send().await {
            Ok(response) if response.status() == reqwest::StatusCode::NOT_FOUND => {
                Ok((compatibility::Feed::default(), None))
            }
            Ok(response) if response.status().is_success() => match response.text().await {
                Ok(json) => compatibility::Feed::parse(&json).map(|feed| (feed, Some(json))),
                Err(error) => Err(error.to_string()),
            },
            Ok(response) => Err(format!("HTTP {}", response.status())),
            Err(error) => Err(error.to_string()),
        };
        let mut state = lock(&self.inner.compatibility);
        match feed {
            Ok((feed, json)) => {
                state.published = feed;
                state.fetched_at = Some(std::time::Instant::now());
                let cache = self.inner.data_dir.join(COMPATIBILITY_CACHE);
                let written = match json {
                    Some(json) => std::fs::write(&cache, json),
                    None => std::fs::remove_file(&cache).or_else(|error| {
                        (error.kind() == std::io::ErrorKind::NotFound)
                            .then_some(())
                            .ok_or(error)
                    }),
                };
                if let Err(error) = written {
                    tracing::warn!(%error, "harness compatibility cache write failed");
                }
            }
            Err(error) => {
                tracing::warn!(%error, %url, "harness compatibility policy unavailable; keeping the last one");
            }
        }
    }

    fn apply_compatibility(&self, harness: HarnessId) {
        let status = self.status(harness);
        let state = lock(&self.inner.compatibility);
        let installed = status
            .installed_version
            .as_deref()
            .and_then(|version| state.verdict(harness, version));
        let held_back = status
            .latest_version
            .as_deref()
            .and_then(|version| state.verdict(harness, version));
        drop(state);
        self.mutate(harness, |status| {
            status.compatibility = installed;
            if let Some(held) = held_back {
                status.latest_version = None;
                if matches!(
                    status.phase,
                    HarnessUpdatePhase::Available | HarnessUpdatePhase::ManualActionRequired
                ) {
                    status.phase = HarnessUpdatePhase::Current;
                }
                status.held_back = Some(held);
            } else if status.latest_version.is_some()
                || status.held_back.as_ref().is_some_and(|held| {
                    status
                        .installed_version
                        .as_deref()
                        .is_some_and(|installed| !version_is_newer(&held.version, installed))
                })
            {
                status.held_back = None;
            }
        });
    }

    pub async fn check_one(&self, harness: HarnessId) -> Result<(), String> {
        self.refresh_compatibility().await;
        let checked = self.check_one_inner(harness).await;
        self.apply_compatibility(harness);
        checked?;
        Ok(())
    }

    async fn check_one_inner(&self, harness: HarnessId) -> Result<(), String> {
        let _operation = self.operation_gate(harness).lock_owned().await;
        if self.settle_if_unmonitored(harness) {
            return Ok(());
        }
        let _check_slot = self
            .inner
            .check_slots
            .acquire()
            .await
            .map_err(|_| "agent update checker is shutting down".to_string())?;
        if self.settle_if_unmonitored(harness) {
            return Ok(());
        }
        self.mutate(harness, |status| {
            status.phase = HarnessUpdatePhase::Checking;
            status.progress = None;
            status.error = None;
        });
        let executable = match self.executable(harness) {
            Ok(path) => path,
            Err(error) => {
                if self.settle_if_unmonitored(harness) {
                    return Ok(());
                }
                return self.fail_check(harness, error);
            }
        };
        let spec = provider(harness);
        let version_lease = self.inner.registry.execution_lease(harness).await;
        let installed = installed_version_of(harness, &executable, spec.version_args).await;
        drop(version_lease);
        let installed = match installed {
            Ok(version) => version,
            Err(error) => {
                if self.settle_if_unmonitored(harness) {
                    return Ok(());
                }
                return self.fail_check(harness, error);
            }
        };
        if let Some(fingerprint) = BinaryFingerprint::of(&executable) {
            lock(&self.inner.checked_binaries).insert(harness, fingerprint);
        }
        let source = if harness.registry().is_some()
            || (harness == HarnessId::Antigravity
                && zeron_harness::acp::is_managed_antigravity_server(&executable))
        {
            HarnessInstallSource::ManagedByZeron
        } else {
            classify_source(&executable)
        };
        if self.settle_if_unmonitored(harness) {
            return Ok(());
        }
        let owner_latest = if let Some(id) = winget_package(&executable) {
            match resolve_winget() {
                Some(winget) => Some(self.winget_latest(&winget, &id).await),
                None => None,
            }
        } else if let Some(app) = scoop_app(&executable) {
            Some(app.latest())
        } else {
            match homebrew_package(&executable).filter(|_| !ownership::mise_managed(&executable)) {
                Some(package) => Some(self.homebrew_latest(&package).await),
                None => None,
            }
        };
        if let Some(latest) = owner_latest {
            return self
                .finish_owner_check(harness, &executable, installed, source, latest)
                .await;
        }
        let latest = match spec.latest {
            LatestSource::AntigravityAcp => self
                .antigravity_acp_latest()
                .await
                .map(UpdateCheck::Version),
            LatestSource::Muse => self.muse_latest().await.map(UpdateCheck::Version),
            LatestSource::Registry => crate::acp_registry::latest_version(harness)
                .await
                .map(UpdateCheck::Version),
            LatestSource::Claude => {
                let channel = if let Some(channel) = claude_cask_channel(&executable) {
                    Some(channel)
                } else {
                    let lease = self.inner.registry.execution_lease(harness).await;
                    let diagnostic =
                        run_command_output(&executable, &["doctor"], COMMAND_TIMEOUT).await;
                    drop(lease);
                    diagnostic
                        .ok()
                        .and_then(|output| parse_claude_release_channel(&output))
                };
                self.mutate(harness, |status| {
                    status.channel = channel.map(str::to_owned)
                });
                match channel {
                    Some(channel) if claude_native_install(&executable) => self
                        .claude_native_release(channel)
                        .await
                        .map(UpdateCheck::Version),
                    Some(channel) => self
                        .npm_release("@anthropic-ai/claude-code", channel)
                        .await
                        .map(UpdateCheck::Version),
                    None => Ok(UpdateCheck::Manual),
                }
            }
            LatestSource::Npm(package) => self.npm_latest(package).await.map(UpdateCheck::Version),
            LatestSource::Opencode => self
                .npm_latest(opencode_release_package(&installed))
                .await
                .map(UpdateCheck::Version),
            LatestSource::Github {
                repository,
                tag_prefix,
            } => self
                .github_latest(repository, tag_prefix)
                .await
                .map(UpdateCheck::Version),
            LatestSource::Command(args) => {
                let lease = self.inner.registry.execution_lease(harness).await;
                let result = run_command_output(&executable, args, COMMAND_TIMEOUT)
                    .await
                    .and_then(|output| {
                        extract_latest_version(&output)
                            .ok_or_else(|| "command returned no recognizable version".into())
                    });
                drop(lease);
                result.map(UpdateCheck::Version)
            }
            LatestSource::Hermes => {
                let lease = self.inner.registry.execution_lease(harness).await;
                let result =
                    run_command_output(&executable, &["update", "--check"], COMMAND_TIMEOUT)
                        .await
                        .and_then(|output| parse_hermes_update_check(&output));
                drop(lease);
                result
            }
            LatestSource::Cursor => self.cursor_latest().await.map(UpdateCheck::Version),
            LatestSource::Manual => Ok(UpdateCheck::Manual),
        };
        if self.settle_if_unmonitored(harness) {
            return Ok(());
        }
        let latest = match latest {
            Err(_) if system_package_path(&executable) => Ok(UpdateCheck::Manual),
            latest => latest,
        };
        let (latest, available) = match latest {
            Ok(UpdateCheck::Version(version)) => {
                let dismissed = lock(&self.inner.prefs)
                    .dismissed_versions
                    .get(&harness)
                    .is_some_and(|dismissed| dismissed == &version);
                let available = version_is_newer(&version, &installed) && !dismissed;
                (Some(version), available)
            }
            Ok(UpdateCheck::Available) => (None, true),
            Ok(UpdateCheck::Current) => (None, false),
            Ok(UpdateCheck::Manual) => {
                let enabled = self.inner.registry.enabled_set().contains(&harness);
                let manual_command = manual_command_for(harness, &executable)
                    .await
                    .or_else(|| Some(spec.manual_command.into()));
                self.mutate(harness, |status| {
                    status.installed_version = Some(installed);
                    status.latest_version = None;
                    status.channel = None;
                    status.source = source;
                    status.can_apply = false;
                    status.manual_command = manual_command;
                    status.phase = if status.policy == HarnessUpdatePolicy::Off || !enabled {
                        HarnessUpdatePhase::Dormant
                    } else {
                        HarnessUpdatePhase::ManualActionRequired
                    };
                    status.checked_at = Some(now_ms());
                    status.error = None;
                });
                return Ok(());
            }

            Err(error) => {
                return self.fail_check_with_installed(harness, installed, source, error);
            }
        };
        let manual_command = manual_command_for(harness, &executable).await;
        let enabled = self.inner.registry.enabled_set().contains(&harness);
        self.mutate(harness, |status| {
            status.installed_version = Some(installed);
            status.latest_version = latest;
            status.source = source;
            status.can_apply = false;
            status.manual_command = manual_command;
            status.phase = if status.policy == HarnessUpdatePolicy::Off || !enabled {
                HarnessUpdatePhase::Dormant
            } else if available {
                HarnessUpdatePhase::Available
            } else {
                HarnessUpdatePhase::Current
            };
            status.checked_at = Some(now_ms());
            status.error = None;
        });
        Ok(())
    }

    async fn finish_owner_check(
        &self,
        harness: HarnessId,
        executable: &Path,
        installed: String,
        source: HarnessInstallSource,
        latest: Result<String, String>,
    ) -> Result<(), String> {
        let latest = match latest {
            Ok(version) => version,
            Err(error) => {
                return self.fail_check_with_installed(harness, installed, source, error);
            }
        };
        if self.settle_if_unmonitored(harness) {
            return Ok(());
        }
        let dismissed = lock(&self.inner.prefs)
            .dismissed_versions
            .get(&harness)
            .is_some_and(|dismissed| dismissed == &latest);
        let available = version_is_newer(&latest, &installed) && !dismissed;
        let manual_command = manual_command_for(harness, executable).await;
        let channel = (harness == HarnessId::ClaudeCode)
            .then(|| claude_cask_channel(executable))
            .flatten()
            .map(str::to_owned);
        let enabled = self.inner.registry.enabled_set().contains(&harness);
        self.mutate(harness, |status| {
            status.installed_version = Some(installed);
            status.latest_version = Some(latest);
            if channel.is_some() {
                status.channel = channel.clone();
            }
            status.source = source;
            status.can_apply = false;
            status.manual_command = manual_command;
            status.phase = if status.policy == HarnessUpdatePolicy::Off || !enabled {
                HarnessUpdatePhase::Dormant
            } else if available {
                HarnessUpdatePhase::Available
            } else {
                HarnessUpdatePhase::Current
            };
            status.checked_at = Some(now_ms());
            status.error = None;
        });
        Ok(())
    }

    async fn winget_latest(&self, winget: &Path, id: &str) -> Result<String, String> {
        let output = run_command_output(
            winget,
            &[
                "show",
                "--id",
                id,
                "--exact",
                "--accept-source-agreements",
                "--disable-interactivity",
            ],
            Duration::from_secs(60),
        )
        .await
        .map_err(|error| format!("WinGet couldn't say which {id} it has: {error}"))?;
        parse_winget_show(&output)
            .ok_or_else(|| format!("WinGet's description of {id} names no version it can install"))
    }

    async fn homebrew_latest(&self, package: &HomebrewPackage) -> Result<String, String> {
        let brew = resolve_brew(&package.brew)?;
        let prefix = package
            .brew
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let says =
            run_command_output_env(&brew, &["--prefix"], COMMAND_TIMEOUT, BREW_INFO_ENV).await?;
        let same = |a: &Path, b: &Path| {
            std::fs::canonicalize(a).unwrap_or_else(|_| a.into())
                == std::fs::canonicalize(b).unwrap_or_else(|_| b.into())
        };
        if let Some(prefix) = &prefix
            && !same(Path::new(says.trim()), prefix)
        {
            return Err(format!(
                "The Homebrew at {} manages {}, not {}, so it can't update this copy",
                brew.display(),
                says.trim(),
                prefix.display()
            ));
        }
        let api = match package.tap {
            None => self.homebrew_api_version(package).await,
            Some(_) => Err("a tap's packages aren't on formulae.brew.sh".into()),
        };
        let local = self.homebrew_local_version(package).await;
        match (api, local) {
            (Ok(api), Ok(local)) => Ok(if version_is_newer(&local, &api) {
                local
            } else {
                api
            }),
            (Ok(version), Err(_)) | (Err(_), Ok(version)) => Ok(version),
            (Err(api), Err(local)) => Err(format!("{api}; {local}")),
        }
    }

    async fn homebrew_api_version(&self, package: &HomebrewPackage) -> Result<String, String> {
        let kind = if package.cask { "cask" } else { "formula" };
        let url = format!(
            "https://formulae.brew.sh/api/{kind}/{}.json",
            homebrew_url_component(&package.token)
        );
        let response = self
            .inner
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("Homebrew version check failed: {error}"))?
            .error_for_status()
            .map_err(|error| format!("Homebrew version check failed: {error}"))?;
        let body = response
            .text()
            .await
            .map_err(|error| format!("Homebrew version response was invalid: {error}"))?;
        parse_homebrew_version(package.cask, &body)
    }

    async fn homebrew_local_version(&self, package: &HomebrewPackage) -> Result<String, String> {
        let brew = resolve_brew(&package.brew)?;
        let name = package.name();
        let args: &[&str] = if package.cask {
            &["info", "--cask", "--json=v2", &name]
        } else {
            &["info", "--formula", "--json=v2", &name]
        };
        let output = run_command_output_env(&brew, args, COMMAND_TIMEOUT, BREW_INFO_ENV).await?;
        parse_homebrew_version(package.cask, &output)
    }

    pub fn dismiss(&self, harness: HarnessId, version: Option<String>) -> HarnessUpdateStatus {
        let version = version.or_else(|| {
            self.snapshot()
                .into_iter()
                .find(|status| status.harness == harness)
                .and_then(|status| status.latest_version)
        });
        if let Some(version) = version {
            lock(&self.inner.prefs)
                .dismissed_versions
                .insert(harness, version);
            self.persist_preferences();
            self.mutate(harness, |status| {
                if status.phase == HarnessUpdatePhase::Available {
                    status.phase = HarnessUpdatePhase::Current;
                }
            });
        }
        self.status(harness)
    }

    pub fn set_policy(
        &self,
        harness: HarnessId,
        policy: HarnessUpdatePolicy,
    ) -> HarnessUpdateStatus {
        lock(&self.inner.prefs).policies.insert(harness, policy);
        self.mutate(harness, |status| {
            status.policy = policy;
            if policy == HarnessUpdatePolicy::Off {
                status.phase = HarnessUpdatePhase::Dormant;
                status.error = None;
            }
        });
        self.persist_preferences();
        if policy != HarnessUpdatePolicy::Off {
            let coordinator = self.clone();
            tokio::spawn(async move {
                let _ = coordinator.check_one(harness).await;
            });
        }
        self.status(harness)
    }

    pub fn refresh_enabled(&self) {
        let enabled = self.inner.registry.enabled_set();
        for harness in &self.order() {
            if !enabled.contains(harness) {
                self.mutate(*harness, |status| {
                    status.phase = HarnessUpdatePhase::Dormant;
                    status.progress = None;
                    status.error = None;
                });
            }
        }
        let woken: Vec<HarnessId> = self
            .snapshot()
            .into_iter()
            .filter(|status| {
                enabled.contains(&status.harness)
                    && status.phase == HarnessUpdatePhase::Dormant
                    && self.policy(status.harness) != HarnessUpdatePolicy::Off
            })
            .map(|status| status.harness)
            .collect();
        if woken.is_empty() {
            return;
        }
        let coordinator = self.clone();
        tokio::spawn(async move {
            for harness in woken {
                let _ = coordinator.check_one(harness).await;
            }
        });
    }

    pub async fn shutdown(&self) {
        self.inner.shutdown.cancel();
        let worker = lock(&self.inner.worker).take();
        if let Some(worker) = worker {
            let _ = worker.await;
        }
    }

    fn policy(&self, harness: HarnessId) -> HarnessUpdatePolicy {
        lock(&self.inner.prefs)
            .policies
            .get(&harness)
            .copied()
            .unwrap_or_default()
    }

    fn status(&self, harness: HarnessId) -> HarnessUpdateStatus {
        lock(&self.inner.statuses)
            .get(&harness)
            .cloned()
            .unwrap_or_else(|| HarnessUpdateStatus {
                harness,
                installed_version: None,
                latest_version: None,
                channel: Some("stable".into()),
                source: HarnessInstallSource::Unknown,
                policy: self.policy(harness),
                phase: HarnessUpdatePhase::Dormant,
                progress: None,
                checked_at: None,
                error: None,
                can_apply: false,
                manual_command: None,
                wait_reason: None,
                compatibility: None,
                held_back: None,
            })
    }

    fn mutate(&self, harness: HarnessId, change: impl FnOnce(&mut HarnessUpdateStatus)) {
        let mut statuses = lock(&self.inner.statuses);
        let snapshot = {
            let policy = self.policy(harness);
            let status = statuses
                .entry(harness)
                .or_insert_with(|| HarnessUpdateStatus {
                    harness,
                    installed_version: None,
                    latest_version: None,
                    channel: Some("stable".into()),
                    source: HarnessInstallSource::Unknown,
                    policy,
                    phase: HarnessUpdatePhase::Dormant,
                    progress: None,
                    checked_at: None,
                    error: None,
                    can_apply: false,
                    manual_command: None,
                    wait_reason: None,
                    compatibility: None,
                    held_back: None,
                });
            status.policy = policy;
            change(status);
            ordered_snapshot(&lock(&self.inner.order), &statuses)
        };
        self.inner.status_tx.send_replace(snapshot);
    }

    fn executable(&self, harness: HarnessId) -> Result<PathBuf, String> {
        self.inner
            .registry
            .resolve(harness)
            .map_err(|error| error.to_string())?
            .executable_path()
            .ok_or_else(|| "agent CLI executable is unavailable".into())
    }

    fn operation_gate(&self, harness: HarnessId) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.inner.operation_gates)
            .entry(harness)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn settle_if_unmonitored(&self, harness: HarnessId) -> bool {
        let monitored = self.policy(harness) != HarnessUpdatePolicy::Off
            && self.inner.registry.enabled_set().contains(&harness);
        if monitored {
            return false;
        }
        self.mutate(harness, |status| {
            status.phase = HarnessUpdatePhase::Dormant;
            status.progress = None;
            status.error = None;
        });
        true
    }

    async fn muse_latest(&self) -> Result<String, String> {
        let channel = std::env::var("MUSE_CHANNEL")
            .ok()
            .filter(|channel| !channel.is_empty())
            .unwrap_or_else(|| "muse-stable".into());
        if !MUSE_CHANNELS.contains(&channel.as_str()) {
            return Err(format!("Muse channel {channel} has no public release feed"));
        }
        let body: serde_json::Value = self
            .inner
            .client
            .get(format!("https://api.meta.ai/muse-code/channels/{channel}"))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| format!("Muse release lookup failed: {error}"))?
            .json()
            .await
            .map_err(|error| format!("Muse release manifest was invalid: {error}"))?;
        body.get("version")
            .and_then(serde_json::Value::as_str)
            .filter(|version| version_numbers(version).is_some())
            .map(str::to_owned)
            .ok_or_else(|| "Muse release manifest names no version".into())
    }

    async fn claude_native_release(&self, channel: &str) -> Result<String, String> {
        let body = self
            .inner
            .client
            .get(format!("{CLAUDE_RELEASES}/{channel}"))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| format!("latest-version check failed: {error}"))?
            .text()
            .await
            .map_err(|error| format!("latest-version response was invalid: {error}"))?;
        let version = body.trim();
        version_numbers(version)
            .map(|_| version.to_owned())
            .ok_or_else(|| "latest-version response contained no version".into())
    }

    async fn cursor_latest(&self) -> Result<String, String> {
        let script = self
            .inner
            .client
            .get(CURSOR_INSTALL)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| format!("Cursor release check failed: {error}"))?
            .text()
            .await
            .map_err(|error| format!("Cursor release check failed: {error}"))?;
        parse_cursor_release(&script).ok_or_else(|| "Cursor's installer names no release".into())
    }

    async fn npm_latest(&self, package: &str) -> Result<String, String> {
        self.npm_release(package, "latest").await
    }

    async fn antigravity_acp_latest(&self) -> Result<String, String> {
        let release = zeron_harness::acp::fetch_antigravity_release(&self.inner.client).await?;
        let version = release.version.clone();
        Ok(version)
    }

    async fn npm_release(&self, package: &str, channel: &str) -> Result<String, String> {
        let encoded = package.replace('/', "%2f");
        let url = format!("https://registry.npmjs.org/{encoded}/{channel}");
        let response = self
            .inner
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("latest-version check failed: {error}"))?
            .error_for_status()
            .map_err(|error| format!("latest-version check failed: {error}"))?;
        let json: serde_json::Value = response
            .json()
            .await
            .map_err(|error| format!("latest-version response was invalid: {error}"))?;
        json.get("version")
            .and_then(serde_json::Value::as_str)
            .filter(|version| version_numbers(version).is_some())
            .map(str::to_owned)
            .ok_or_else(|| "latest-version response contained no version".into())
    }

    async fn github_latest(&self, repository: &str, tag_prefix: &str) -> Result<String, String> {
        let url = format!("https://api.github.com/repos/{repository}/releases/latest");
        let response = self
            .inner
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("latest-version check failed: {error}"))?
            .error_for_status()
            .map_err(|error| format!("latest-version check failed: {error}"))?;
        let json: serde_json::Value = response
            .json()
            .await
            .map_err(|error| format!("latest-version response was invalid: {error}"))?;
        json.get("tag_name")
            .and_then(serde_json::Value::as_str)
            .and_then(|tag| tag.strip_prefix(tag_prefix))
            .filter(|version| version_numbers(version).is_some())
            .map(str::to_owned)
            .ok_or_else(|| "latest-version response contained no version".into())
    }

    fn fail_check(&self, harness: HarnessId, error: String) -> Result<(), String> {
        let enabled = self.inner.registry.enabled_set().contains(&harness);
        self.mutate(harness, |status| {
            if status.policy == HarnessUpdatePolicy::Off || !enabled {
                status.phase = HarnessUpdatePhase::Dormant;
                status.error = None;
            } else {
                status.phase = HarnessUpdatePhase::Failed;
                status.checked_at = Some(now_ms());
                status.error = Some(HarnessUpdateFailure {
                    message: error.clone(),
                    retryable: true,
                    kind: HarnessUpdateFailureKind::Check,
                });
            }
        });
        Err(error)
    }

    fn fail_check_with_installed(
        &self,
        harness: HarnessId,
        installed: String,
        source: HarnessInstallSource,
        error: String,
    ) -> Result<(), String> {
        self.mutate(harness, |status| {
            status.installed_version = Some(installed);
            status.source = source;
        });
        self.fail_check(harness, error)
    }

    fn persist_preferences(&self) {
        let prefs = lock(&self.inner.prefs);
        let json = match serde_json::to_string_pretty(&*prefs) {
            Ok(json) => json,
            Err(error) => {
                tracing::warn!(%error, "harness update preferences serialize failed");
                return;
            }
        };
        let temp = self.inner.prefs_path.with_extension("json.tmp");
        if let Err(error) = std::fs::write(&temp, json)
            .and_then(|()| std::fs::rename(&temp, &self.inner.prefs_path))
        {
            tracing::warn!(%error, "harness update preferences save failed");
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ordered_snapshot(
    order: &[HarnessId],
    statuses: &HashMap<HarnessId, HarnessUpdateStatus>,
) -> Vec<HarnessUpdateStatus> {
    order
        .iter()
        .filter_map(|id| statuses.get(id).cloned())
        .collect()
}

fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+'))
}

fn homebrew_token_ok(token: &str) -> bool {
    let Some(first) = token.chars().next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && token.len() <= 128
        && token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '_' | '.' | '@'))
        && !token.ends_with(".rb")
        && !token.ends_with(".json")
}

fn homebrew_url_component(token: &str) -> String {
    let mut encoded = String::new();
    for byte in token.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

fn homebrew_package(path: &Path) -> Option<HomebrewPackage> {
    if !cfg!(unix) {
        return None;
    }
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let components: Vec<_> = canonical.components().collect();
    let (index, cask) =
        components
            .iter()
            .enumerate()
            .find_map(|(index, component)| match component.as_os_str().to_str()? {
                "Caskroom" => Some((index, true)),
                "Cellar" => Some((index, false)),
                _ => None,
            })?;
    let token = components.get(index + 1)?.as_os_str().to_str()?;
    if !homebrew_token_ok(token) {
        return None;
    }
    let is_normal = |offset: usize| {
        matches!(
            components.get(index + offset),
            Some(std::path::Component::Normal(_))
        )
    };
    if !is_normal(2) || !is_normal(3) {
        return None;
    }
    if !cask
        && !matches!(
            components[index + 3].as_os_str().to_str(),
            Some("bin" | "libexec")
        )
    {
        return None;
    }
    let mut prefix = PathBuf::new();
    for component in &components[..index] {
        prefix.push(component);
    }
    if prefix.as_os_str().is_empty() {
        return None;
    }
    let mut keg = prefix.clone();
    keg.push(if cask { "Caskroom" } else { "Cellar" });
    keg.push(token);
    let receipt = if cask {
        keg.join(".metadata").join("INSTALL_RECEIPT.json")
    } else {
        keg.join(components[index + 2].as_os_str())
            .join("INSTALL_RECEIPT.json")
    };
    Some(HomebrewPackage {
        brew: prefix.join("bin").join("brew"),
        cask,
        token: token.to_string(),
        tap: homebrew_tap(&receipt),
    })
}

fn resolve_brew(preferred: &Path) -> Result<PathBuf, String> {
    if preferred.is_file() {
        Ok(preferred.to_path_buf())
    } else {
        Err(format!("Homebrew was not found at {}", preferred.display()))
    }
}

fn parse_homebrew_version(cask: bool, body: &str) -> Result<String, String> {
    let json: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| format!("Homebrew version response was invalid: {error}"))?;
    let version = if cask {
        json.get("version")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                json.pointer("/casks/0/version")
                    .and_then(serde_json::Value::as_str)
            })
    } else {
        json.pointer("/versions/stable")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                json.pointer("/formulae/0/versions/stable")
                    .and_then(serde_json::Value::as_str)
            })
    }
    .map(str::trim)
    .filter(|version| !version.is_empty())
    .ok_or_else(|| "Homebrew version response contained no version".to_string())?;
    let comparable = version.split(',').next().unwrap_or(version).trim();
    if version_numbers(comparable).is_none() {
        return Err(format!("Homebrew version {version} is not comparable"));
    }
    Ok(comparable.to_string())
}

fn classify_source(path: &Path) -> HarnessInstallSource {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = format!("{}\n{}", path.display(), canonical.display()).to_ascii_lowercase();
    if text.contains("/.cargo/bin/") {
        HarnessInstallSource::Cargo
    } else if text.contains("node_modules")
        || text.contains("/.nvm/")
        || text.contains("/.volta/")
        || text.contains("/.bun/")
        || text.contains("/pnpm/")
    {
        HarnessInstallSource::Npm
    } else if text.contains("homebrew") || text.contains("/cellar/") || text.contains("/caskroom/")
    {
        HarnessInstallSource::Homebrew
    } else {
        HarnessInstallSource::Vendor
    }
}

fn claude_package_manager_command_for(harness: HarnessId, path: &Path) -> Option<String> {
    (harness == HarnessId::ClaudeCode)
        .then(|| claude_package_manager_command(path))
        .flatten()
}

fn claude_package_manager_command(path: &Path) -> Option<String> {
    if let Some(package) = homebrew_package(path) {
        return Some(package.upgrade_command());
    }
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = format!("{}\n{}", path.display(), canonical.display())
        .replace('\\', "/")
        .to_ascii_lowercase();
    if text.contains("/winget/") || text.contains("/microsoft/winget/") {
        Some("winget upgrade Anthropic.ClaudeCode".into())
    } else if text.contains("/chocolatey/") {
        Some("choco upgrade claude-code".into())
    } else if canonical.starts_with("/usr/bin")
        || canonical.starts_with("/nix/store")
        || canonical.starts_with("/snap")
    {
        Some("Update Claude Code with the system package manager that installed it".into())
    } else {
        None
    }
}

const CLAUDE_RELEASES: &str = "https://downloads.claude.ai/claude-code-releases";
const CURSOR_INSTALL: &str = "https://cursor.com/install";

fn claude_native_install(executable: &Path) -> bool {
    let real = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    real.parent()
        .filter(|versions| versions.file_name().is_some_and(|name| name == "versions"))
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|name| name == "claude")
}

fn parse_cursor_release(script: &str) -> Option<String> {
    const MARK: &str = "downloads.cursor.com/lab/";
    script.match_indices(MARK).find_map(|(at, _)| {
        let rest = &script[at + MARK.len()..];
        let release = &rest[..rest.find('/')?];
        (release.len() <= 64
            && release
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
        .then(|| release.to_owned())
        .filter(|release| version_numbers(release).is_some())
    })
}

fn claude_cask_channel(path: &Path) -> Option<&'static str> {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = canonical
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    for owner in ["/caskroom/", "/cellar/"] {
        if text.contains(&format!("{owner}claude-code@latest/")) {
            return Some("latest");
        }
        if text.contains(&format!("{owner}claude-code/")) {
            return Some("stable");
        }
    }
    None
}

fn parse_claude_release_channel(output: &str) -> Option<&'static str> {
    output.lines().find_map(
        |line| match line.trim().strip_prefix("Auto-update channel:")?.trim() {
            "stable" => Some("stable"),
            "latest" => Some("latest"),
            _ => None,
        },
    )
}

fn parse_hermes_update_check(output: &str) -> Result<UpdateCheck, String> {
    for line in output.lines() {
        let line = line.trim_start_matches(|ch: char| !ch.is_ascii_alphanumeric());
        if line == "Already up to date."
            || line.starts_with("No newer release")
            || line.starts_with("Up to date with the latest release")
            || line.starts_with("Holding at this build")
            || line.starts_with("This checkout is newer than the selected release")
        {
            return Ok(UpdateCheck::Current);
        }
        if line.starts_with("Update available: ") && line.contains(" behind ")
            || line.starts_with("Update available (behind ") && line.ends_with(").")
            || line.starts_with("Selected release available")
        {
            return Ok(UpdateCheck::Available);
        }
    }
    let reason = output
        .lines()
        .map(|line| line.trim_start_matches(|ch: char| !ch.is_ascii_alphanumeric()))
        .rfind(|line| !line.is_empty());
    Err(match reason {
        Some(reason) => format!(
            "Hermes's update check didn't say whether there's an update: {}",
            first_chars(reason, 200)
        ),
        None => "Hermes's update check didn't say whether there's an update".into(),
    })
}

async fn installed_version_of(
    harness: HarnessId,
    executable: &Path,
    args: &[&str],
) -> Result<String, String> {
    if let Some(agent) = harness.registry() {
        return zeron_harness::acp_registry::record(agent)
            .map(|record| record.version)
            .filter(|version| !version.is_empty())
            .ok_or_else(|| "the agent isn't added on this device".into());
    }
    run_version_command(harness, executable, args).await
}

async fn run_version_command(
    harness: HarnessId,
    executable: &Path,
    args: &[&str],
) -> Result<String, String> {
    let output = run_command_output(executable, args, COMMAND_TIMEOUT).await?;
    installed_version(harness, &output)
        .ok_or_else(|| "command returned no recognizable version".into())
}

const BREW_INFO_ENV: &[(&str, &str)] = &[
    ("NONINTERACTIVE", "1"),
    ("HOMEBREW_NO_ANALYTICS", "1"),
    ("HOMEBREW_NO_ENV_HINTS", "1"),
    ("HOMEBREW_NO_EMOJI", "1"),
    ("HOMEBREW_NO_AUTO_UPDATE", "1"),
];

#[cfg(unix)]
struct ProbeProcessGroup(libc::pid_t);

#[cfg(unix)]
impl Drop for ProbeProcessGroup {
    fn drop(&mut self) {
        unsafe { libc::kill(-self.0, libc::SIGKILL) };
    }
}

async fn run_command_output(
    executable: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    run_command_output_env(executable, args, timeout, &[]).await
}

async fn run_command_output_env(
    executable: &Path,
    args: &[&str],
    timeout: Duration,
    env: &[(&str, &str)],
) -> Result<String, String> {
    run_command_output_watched(executable, args, timeout, env).await
}

#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn pending_question(tail: &[u8]) -> Option<String> {
    let start = tail.len().saturating_sub(4096);
    let text = String::from_utf8_lossy(&tail[start..]);
    let line = text
        .lines()
        .map(str::trim)
        .rev()
        .find(|line| line.chars().any(char::is_alphanumeric))?;
    let lower = line.to_ascii_lowercase();
    let unfinished = !text.ends_with('\n');
    let asks = [
        "(y/n)",
        "[y/n]",
        "(yes/no)",
        "[yes/no]",
        "(y)",
        "[y]",
        "y/n?",
        "press any key",
        "press enter",
        "● yes / ○ no",
        "○ yes / ● no",
        "› yes",
        "› no",
    ]
    .iter()
    .any(|marker| lower.contains(marker));
    (asks || (unfinished && line.ends_with('?'))).then(|| {
        first_chars(line.trim_start_matches(|c: char| !c.is_alphanumeric()), 160).into_owned()
    })
}

impl std::error::Error for Refused {}

async fn run_command_output_watched(
    executable: &Path,
    args: &[&str],
    timeout: Duration,
    env: &[(&str, &str)],
) -> Result<String, String> {
    let mut command = Command::new(executable);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env("NO_COLOR", "1")
        .env("CLAUDE_CODE_ENTRYPOINT", "piton");
    for (key, value) in NONINTERACTIVE_ENV.iter().chain(env) {
        if *key != "PATH" {
            command.env(*key, *value);
        }
    }
    let ahead: Vec<PathBuf> = env
        .iter()
        .filter(|(key, _)| *key == "PATH")
        .flat_map(|(_, value)| std::env::split_paths(value).collect::<Vec<_>>())
        .collect();
    zeron_harness::compose_child_path_ahead(&mut command, executable, &ahead);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not run {}: {error}", executable.display()))?;
    #[cfg(unix)]
    let group =
        ProbeProcessGroup(child.id().expect("newly spawned probe has a PID") as libc::pid_t);
    let mut stdout = child.stdout.take().expect("probe stdout is piped");
    let mut stderr = child.stderr.take().expect("probe stderr is piped");
    let mut stdout_bytes = Vec::new();
    let mut stderr_bytes = Vec::new();
    let out_question: Mutex<Option<(tokio::time::Instant, String)>> = Mutex::new(None);
    let err_question: Mutex<Option<(tokio::time::Instant, String)>> = Mutex::new(None);
    let name = executable
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| executable.display().to_string());
    let stalled = async {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            for slot in [&out_question, &err_question] {
                if let Some((since, line)) = lock(slot).clone()
                    && since.elapsed() >= PROMPT_STALL
                {
                    return std::io::Error::other(Refused(format!(
                        "{name} stopped to ask \u{201c}{line}\u{201d}, and nobody can answer it here"
                    )));
                }
            }
        }
    };
    let result = tokio::time::timeout(timeout, async {
        tokio::select! {
            joined = async {
                tokio::try_join!(
                    child.wait(),
                    read_tail_watched(&mut stdout, &mut stdout_bytes, &out_question),
                    read_tail_watched(&mut stderr, &mut stderr_bytes, &err_question),
                )
            } => joined,
            error = stalled => Err(error),
        }
    })
    .await;
    #[cfg(unix)]
    drop(group);
    let status = match result {
        Ok(Ok((status, _, _))) => status,
        error => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Err(match error {
                Err(_) => format!(
                    "{name} was still running after {}, so it was stopped",
                    spoken(timeout)
                ),
                Ok(Err(error)) if error.get_ref().is_some_and(|inner| inner.is::<Refused>()) => {
                    tracing::warn!(
                        executable = %executable.display(),
                        output = %last_chars(
                            &String::from_utf8_lossy(&[stdout_bytes, stderr_bytes].concat()),
                            4000
                        ),
                        "agent CLI check stopped to ask a question; stopped it"
                    );
                    error.to_string()
                }
                Ok(Err(error)) => format!("could not run {}: {error}", executable.display()),
                Ok(Ok(_)) => unreachable!(),
            });
        }
    };
    let output = std::process::Output {
        status,
        stdout: stdout_bytes,
        stderr: stderr_bytes,
    };
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if !output.status.success() {
        let detail = if stderr.is_empty() { &stdout } else { &stderr };
        tracing::warn!(
            executable = %executable.display(),
            status = %output.status,
            output = %last_chars(detail, 4000),
            "agent CLI command failed"
        );
        let how = match output.status.code() {
            Some(code) => format!("failed (exit code {code})"),
            None => "was stopped by a signal".to_owned(),
        };
        return Err(format!(
            "{name} {how}{}",
            failure_summary(detail)
                .map(|line| format!(": {line}"))
                .unwrap_or_default()
        ));
    }
    Ok(if stdout.is_empty() { stderr } else { stdout })
}

fn spoken(d: Duration) -> String {
    let secs = d.as_secs();
    match secs {
        0..60 => format!("{secs} second{}", if secs == 1 { "" } else { "s" }),
        _ => {
            let minutes = secs.div_ceil(60);
            format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
        }
    }
}

const OUTPUT_CAP: usize = 1024 * 1024;

async fn read_tail_watched(
    pipe: &mut (impl tokio::io::AsyncRead + Unpin),
    tail: &mut Vec<u8>,
    question: &Mutex<Option<(tokio::time::Instant, String)>>,
) -> std::io::Result<()> {
    use tokio::io::AsyncReadExt as _;
    let mut chunk = [0_u8; 16 * 1024];
    loop {
        let read = pipe.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        tail.extend_from_slice(&chunk[..read]);
        *lock(question) = pending_question(tail).map(|line| (tokio::time::Instant::now(), line));
        if tail.len() > 2 * OUTPUT_CAP {
            tail.drain(..tail.len() - OUTPUT_CAP);
        }
    }
    if tail.len() > OUTPUT_CAP {
        tail.drain(..tail.len() - OUTPUT_CAP);
    }
    Ok(())
}

fn failure_summary(output: &str) -> Option<String> {
    const BOILERPLATE: &[&str] = &[
        "for help, run",
        "a complete log of this run can be found in",
        "run with --verbose",
        "run `brew",
        "please report",
    ];
    let meaningful = |line: &&str| {
        line.chars().any(char::is_alphanumeric) && {
            let lower = line.to_ascii_lowercase();
            !BOILERPLATE.iter().any(|noise| lower.contains(noise))
        }
    };
    let lines = || output.lines().map(str::trim).rev();
    let line = lines()
        .find(meaningful)
        .or_else(|| lines().find(|line| line.chars().any(char::is_alphanumeric)))?;
    Some(first_chars(line, 300).into_owned())
}

fn first_chars(text: &str, max: usize) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &text[..cut]).into(),
        None => text.into(),
    }
}

fn last_chars(text: &str, max: usize) -> &str {
    let start = text
        .char_indices()
        .rev()
        .nth(max.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    &text[start..]
}

fn version_tokens(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|character: char| {
        !(character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '+'))
    })
    .filter(|candidate| version_numbers(candidate).is_some())
    .map(|candidate| candidate.trim_start_matches('v').to_owned())
}

fn extract_version(text: &str) -> Option<String> {
    version_tokens(text).next()
}

fn installed_version(harness: HarnessId, output: &str) -> Option<String> {
    if harness == HarnessId::Antigravity {
        return zeron_harness::acp::antigravity_build_version(output)
            .or_else(|| output.lines().next().and_then(extract_version));
    }
    if harness == HarnessId::Muse {
        return muse_build_version(output).or_else(|| extract_version(output));
    }
    extract_version(output)
}

fn muse_build_version(output: &str) -> Option<String> {
    version_tokens(output).find(|version| {
        version
            .split_once("-R")
            .is_some_and(|(_, build)| build.starts_with(|c: char| c.is_ascii_digit()))
    })
}

fn extract_latest_version(text: &str) -> Option<String> {
    version_tokens(text).last()
}

fn version_numbers(version: &str) -> Option<Vec<u64>> {
    let version = version.trim().trim_start_matches('v');
    let numeric = version.split(['-', '+']).next()?;
    let mut values: Vec<u64> = numeric
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if let Some(revision) = version
        .split_once('-')
        .and_then(|(_, rest)| rest.split('+').next()?.strip_prefix('R'))
        && let Ok(parts) = revision
            .split('.')
            .map(str::parse)
            .collect::<Result<Vec<u64>, _>>()
    {
        values.resize(values.len().max(3), 0);
        values.extend(parts);
    }
    (values.len() >= 2).then_some(values)
}

fn path_parts(path: &Path) -> Vec<String> {
    path.to_string_lossy()
        .split(['\\', '/'])
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn winget_package(executable: &Path) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let canonical = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    [executable, canonical.as_path()]
        .into_iter()
        .find_map(winget_id_in)
}

fn winget_id_in(path: &Path) -> Option<String> {
    let parts = path_parts(path);
    parts.windows(3).find_map(|window| {
        if !window[0].eq_ignore_ascii_case("winget") || !window[1].eq_ignore_ascii_case("packages")
        {
            return None;
        }
        let folder = &window[2];
        let lower = folder.to_ascii_lowercase();
        let cut = lower
            .find("_microsoft.winget.source_")
            .or_else(|| folder.rfind('_'))?;
        let id = &folder[..cut];
        let valid = id.contains('.')
            && id.len() <= 128
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
        valid.then(|| id.to_owned())
    })
}

fn parse_winget_show(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let version = line.trim().strip_prefix("Version:")?.trim();
        version_numbers(version).map(|_| version.to_owned())
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScoopApp {
    root: PathBuf,
    app: String,
    global: bool,
}

impl ScoopApp {
    fn command(&self) -> String {
        if self.global {
            format!("scoop update {} --global", self.app)
        } else {
            format!("scoop update {}", self.app)
        }
    }

    fn latest(&self) -> Result<String, String> {
        let app_dir = self.root.join("apps").join(&self.app).join("current");
        let receipt: serde_json::Value = ["scoop-install.json", "install.json"]
            .iter()
            .find_map(|name| std::fs::read_to_string(app_dir.join(name)).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .ok_or_else(|| format!("Scoop's record of {} couldn't be read", self.app))?;
        let bucket = receipt
            .get("bucket")
            .and_then(serde_json::Value::as_str)
            .filter(|bucket| safe_component(bucket))
            .ok_or_else(|| format!("Scoop doesn't say which bucket {} came from", self.app))?;
        let manifest = self
            .root
            .join("buckets")
            .join(bucket)
            .join("bucket")
            .join(format!("{}.json", self.app));
        let manifest: serde_json::Value = std::fs::read_to_string(&manifest)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .ok_or_else(|| format!("Scoop's {bucket} bucket has no manifest for {}", self.app))?;
        manifest
            .get("version")
            .and_then(serde_json::Value::as_str)
            .filter(|version| version_numbers(version).is_some())
            .map(str::to_owned)
            .ok_or_else(|| format!("Scoop's manifest for {} names no version", self.app))
    }
}

fn scoop_app(executable: &Path) -> Option<ScoopApp> {
    if !cfg!(windows) {
        return None;
    }
    let shim = executable.with_extension("shim");
    let target = std::fs::read_to_string(&shim)
        .ok()
        .and_then(|text| scoop_shim_target(&text));
    let canonical = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    [
        target.as_deref(),
        Some(executable),
        Some(canonical.as_path()),
    ]
    .into_iter()
    .flatten()
    .find_map(scoop_app_in)
}

fn scoop_shim_target(shim: &str) -> Option<PathBuf> {
    shim.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "path").then(|| PathBuf::from(value.trim().trim_matches('"')))
    })
}

fn scoop_app_in(path: &Path) -> Option<ScoopApp> {
    let parts = path_parts(path);
    let at = parts.windows(3).position(|w| {
        w[0].to_ascii_lowercase().contains("scoop") && w[1].eq_ignore_ascii_case("apps")
    })?;
    let app = parts.get(at + 2)?.clone();
    parts.get(at + 4)?;
    if !homebrew_token_ok(&app) || app.eq_ignore_ascii_case("scoop") {
        return None;
    }
    let root = path
        .ancestors()
        .find(|ancestor| {
            ancestor
                .file_name()
                .is_some_and(|name| name.to_string_lossy() == parts[at])
                && path.starts_with(ancestor.join("apps").join(&app))
        })?
        .to_path_buf();
    let global = parts
        .iter()
        .take(at + 1)
        .any(|part| part.eq_ignore_ascii_case("programdata"));
    Some(ScoopApp { root, app, global })
}

fn chocolatey_package(harness: HarnessId, executable: &Path) -> Option<String> {
    let canonical = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    for path in [executable, canonical.as_path()] {
        let parts = path_parts(path);
        let Some(at) = parts
            .iter()
            .position(|part| part.eq_ignore_ascii_case("chocolatey"))
        else {
            continue;
        };
        match parts
            .get(at + 1)
            .map(|part| part.to_ascii_lowercase())
            .as_deref()
        {
            Some("lib") => {
                if let Some(package) = parts
                    .get(at + 2)
                    .filter(|package| homebrew_token_ok(package))
                {
                    return Some(package.clone());
                }
            }
            Some("bin") => {
                return Some(
                    match harness {
                        HarnessId::ClaudeCode => "claude-code",
                        HarnessId::Opencode => "opencode",
                        HarnessId::Codex => "codex",
                        _ => return Some("<package>".into()),
                    }
                    .into(),
                );
            }
            _ => {}
        }
    }
    None
}

const SYSTEM_PACKAGE: &str = "The system's package manager installed this copy, and only an \
                              administrator can update it. Update it with that package manager \
                              (apt, dnf, pacman, nix, snap)";

fn system_package_path(executable: &Path) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let canonical = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    [
        "/usr/bin",
        "/usr/sbin",
        "/usr/lib",
        "/usr/libexec",
        "/usr/share",
        "/nix/store",
        "/snap",
        "/var/lib/flatpak",
    ]
    .iter()
    .any(|root| canonical.starts_with(root))
}

async fn system_package_command(executable: &Path) -> Option<String> {
    let canonical = std::fs::canonicalize(executable).ok()?;
    let path = canonical.to_str()?;
    if canonical.starts_with("/snap") {
        let name = canonical.iter().nth(2)?.to_str()?;
        return Some(format!("sudo snap refresh {name}"));
    }
    if canonical.starts_with("/nix/store") {
        return Some("nix profile upgrade --all (or update the NixOS or home-manager configuration that installs it)".into());
    }
    let ask = |program: &'static str, args: Vec<&'static str>| async move {
        let program = [
            Path::new("/usr/bin").join(program),
            Path::new("/bin").join(program),
        ]
        .into_iter()
        .find(|candidate| candidate.is_file())?;
        let mut args: Vec<&str> = args;
        args.push(path);
        run_command_output(&program, &args, Duration::from_secs(5))
            .await
            .ok()
    };
    if let Some(output) = ask("dpkg-query", vec!["-S"]).await {
        let package = output.lines().next()?.split(':').next()?.trim().to_owned();
        if homebrew_token_ok(&package) {
            return Some(format!("sudo apt install --only-upgrade {package}"));
        }
    }
    if let Some(output) = ask("rpm", vec!["-qf", "--qf", "%{NAME}\\n"]).await {
        let package = output.lines().next()?.trim().to_owned();
        if homebrew_token_ok(&package) {
            return Some(format!("sudo dnf upgrade {package}"));
        }
    }
    if let Some(output) = ask("pacman", vec!["-Qqo"]).await {
        let package = output.lines().next()?.trim().to_owned();
        if homebrew_token_ok(&package) {
            return Some(format!("sudo pacman -S {package}"));
        }
    }
    None
}

fn resolve_winget() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    winget_from(
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("LOCALAPPDATA").as_deref(),
    )
}

fn winget_from(
    path: Option<&std::ffi::OsStr>,
    local_app_data: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let on_path = path
        .into_iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join("winget.exe"));
    let alias = local_app_data.map(|dir| {
        Path::new(dir)
            .join("Microsoft")
            .join("WindowsApps")
            .join("winget.exe")
    });
    on_path
        .chain(alias)
        .find(|candidate| candidate.symlink_metadata().is_ok())
}

fn opencode_release_package(installed: &str) -> &'static str {
    if version_numbers(installed)
        .and_then(|numbers| numbers.first().copied())
        .is_some_and(|major| major >= 2)
    {
        "@opencode/cli"
    } else {
        "opencode-ai"
    }
}

fn version_is_newer(latest: &str, installed: &str) -> bool {
    match (version_numbers(latest), version_numbers(installed)) {
        (Some(mut latest_numbers), Some(mut installed_numbers)) => {
            let width = latest_numbers.len().max(installed_numbers.len());
            latest_numbers.resize(width, 0);
            installed_numbers.resize(width, 0);
            match latest_numbers.cmp(&installed_numbers) {
                std::cmp::Ordering::Equal => {
                    prerelease_is_newer(prerelease(latest), prerelease(installed))
                }
                ordering => ordering.is_gt(),
            }
        }
        _ => false,
    }
}

fn prerelease(version: &str) -> Option<&str> {
    let version = version.trim().trim_start_matches('v');
    let label = version.split('+').next()?.split_once('-')?.1;
    let lower = label.to_ascii_lowercase();
    [
        "alpha", "beta", "rc", "pre", "preview", "canary", "next", "dev", "nightly",
    ]
    .iter()
    .any(|tag| lower.starts_with(tag))
    .then_some(label)
}

fn prerelease_is_newer(latest: Option<&str>, installed: Option<&str>) -> bool {
    match (latest, installed) {
        (None, Some(_)) => true,
        (Some(latest), Some(installed)) => {
            let mut latest = latest.split('.');
            let mut installed = installed.split('.');
            loop {
                match (latest.next(), installed.next()) {
                    (Some(a), Some(b)) => {
                        let ordering = match (a.parse::<u64>(), b.parse::<u64>()) {
                            (Ok(a), Ok(b)) => a.cmp(&b),
                            (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                            (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                            (Err(_), Err(_)) => a.cmp(b),
                        };
                        if ordering.is_ne() {
                            return ordering.is_gt();
                        }
                    }
                    (Some(_), None) => return true,
                    _ => return false,
                }
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LatestSource, extract_latest_version, extract_version, installed_version,
        opencode_release_package, provider, version_is_newer,
    };
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;
    use futures::StreamExt as _;
    use zeron_harness::{Harness, HarnessError, RunControls};
    use zeron_proto::{
        AgentEvent, HarnessId, HarnessUpdatePhase, Model, ReasoningLevel, RunRequest, SteeringMode,
    };

    use crate::registry::HarnessRegistry;

    struct ExecutableHarness(PathBuf, HarnessId);

    #[cfg(unix)]
    #[tokio::test]
    async fn probe_timeout_stops_descendants_before_returning() {
        for leader_exits in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let marker = temp.path().join("mutated");
            let ready = temp.path().join("ready");
            let script = format!(
                "echo $$ > \"$2\"; /bin/sh -c 'sleep 0.5; echo mutated > \"$1\"' sh \"$1\" & {}",
                if leader_exits { "exit 0" } else { "wait" }
            );
            let result = super::run_command_output(
                std::path::Path::new("/bin/sh"),
                &[
                    "-c",
                    &script,
                    "sh",
                    marker.to_str().unwrap(),
                    ready.to_str().unwrap(),
                ],
                Duration::from_millis(250),
            )
            .await;
            assert!(result.unwrap_err().contains("was still running after"));
            let pid: i32 = std::fs::read_to_string(&ready)
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(
                !marker.exists(),
                "installer descendant outlived its execution lease"
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_update_probe_stops_descendants() {
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("mutated");
        let ready = temp.path().join("ready");
        let args = [
            "-c",
            "/bin/sh -c 'echo ready > \"$2\"; sleep 0.5; echo mutated > \"$1\"' sh \"$1\" \"$2\" & wait",
            "sh",
            marker.to_str().unwrap(),
            ready.to_str().unwrap(),
        ];
        let mut probe = Box::pin(super::run_command_output(
            std::path::Path::new("/bin/sh"),
            &args,
            Duration::from_secs(10),
        ));
        tokio::select! {
            result = &mut probe => panic!("probe ended early: {result:?}"),
            _ = async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    while !ready.exists() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }).await.unwrap();
            } => {}
        }
        drop(probe);
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(
            !marker.exists(),
            "cancelled probe left an installer running"
        );
    }

    #[async_trait]
    impl Harness for ExecutableHarness {
        fn id(&self) -> HarnessId {
            self.1
        }

        fn display_name(&self) -> &str {
            "Fixture"
        }

        fn supports_steering(&self) -> bool {
            false
        }

        fn steering_mode(&self) -> SteeringMode {
            SteeringMode::TurnBoundary
        }

        fn reasoning_levels(&self) -> &[ReasoningLevel] {
            &[]
        }

        fn executable_path(&self) -> Option<PathBuf> {
            Some(self.0.clone())
        }

        async fn models(&self) -> Result<Vec<Model>, HarnessError> {
            Ok(Vec::new())
        }

        async fn run(
            &self,
            _request: RunRequest,
            _controls: RunControls,
        ) -> Result<
            futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>,
            HarnessError,
        > {
            Ok(futures::stream::empty().boxed())
        }
    }

    #[test]
    fn extracts_versions_from_vendor_output() {
        assert_eq!(
            extract_version("codex 0.155.1 (Node.js v22.4.0)"),
            Some("0.155.1".into())
        );
        assert_eq!(
            extract_version("claude 2.1.228 (stable)"),
            Some("2.1.228".into())
        );
        assert_eq!(
            extract_version("latest: v1.4.0\ninstalled: 1.3.2"),
            Some("1.4.0".into())
        );
        assert_eq!(extract_version("no release here"), None);
    }

    #[test]
    fn antigravity_version_uses_the_build_label_instead_of_the_branch_revision() {
        let output = "Built on Wed Sep  2 19:52:52 2026 (1788375172)\nBuilt from changelist 975248206 in a mint client based on //depot/branches/agy_acp_server_release_branch/973763860.1/google3\nBuild label: agy_acp_server_1.1.1\nBuild platform: darwin_arm64";
        assert_eq!(
            installed_version(HarnessId::Antigravity, output),
            Some("1.1.1".into())
        );
        let output = "Built on Wed Sep 23 17:09:50 2026 (1790179790)\nBuilt from changelist 986799458 in a mint client based on //depot/branches/agy_acp_server_release_branch/982565062.1/google3\nBuild label: 1.2.1\nBuild platform: darwin_arm64";
        assert_eq!(
            installed_version(HarnessId::Antigravity, output),
            Some("1.2.1".into())
        );
        assert_eq!(
            installed_version(HarnessId::Antigravity, "1.5.15\n"),
            Some("1.5.15".into())
        );
        assert_eq!(
            installed_version(HarnessId::Antigravity, "agy_acp_server 1.2.3"),
            Some("1.2.3".into())
        );
        assert_eq!(
            installed_version(HarnessId::Antigravity, "Built on Sep 2"),
            None
        );
    }

    #[test]
    fn antigravity_checks_the_acp_registry() {
        assert!(matches!(
            provider(HarnessId::Antigravity).latest,
            LatestSource::AntigravityAcp
        ));
    }

    #[test]
    fn update_checks_report_the_candidate_after_the_installed_version() {
        assert_eq!(
            extract_latest_version(
                "A new version of Grok Build is available: 1.0.4 -> 1.0.41 [stable]"
            ),
            Some("1.0.41".into())
        );
        assert_eq!(
            extract_latest_version("grok 1.0.41 (d846eb93d9) [stable]"),
            Some("1.0.41".into())
        );
        assert_eq!(extract_latest_version("no release here"), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn command_update_check_offers_the_newer_release() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("grok");
        std::fs::write(
            &executable,
            "#!/bin/sh\ncase \"$1:$2\" in\n  version:) echo 'grok 1.0.4 (d846eb93d9) [stable]' ;;\n  update:--check) echo 'A new version of Grok Build is available: 1.0.4 -> 1.0.41 [stable]' ;;\n  *) exit 2 ;;\nesac\n",
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(executable, HarnessId::Grok)));
        let coordinator = super::HarnessUpdateCoordinator::new(temp.path(), registry);
        coordinator.check_one(HarnessId::Grok).await.unwrap();
        let status = coordinator.status(HarnessId::Grok);
        assert_eq!(status.phase, HarnessUpdatePhase::Available);
        assert_eq!(status.installed_version.as_deref(), Some("1.0.4"));
        assert_eq!(status.latest_version.as_deref(), Some("1.0.41"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn legacy_auto_policy_only_reminds_and_external_updates_are_detected() {
        let (temp, initial) = check_fixture();
        std::fs::write(
            temp.path().join("harness-update-prefs.json"),
            r#"{"policies":{"grok":"auto-when-idle"}}"#,
        )
        .unwrap();
        let coordinator =
            super::HarnessUpdateCoordinator::new(temp.path(), initial.inner.registry.clone());
        coordinator.check_all().await;
        let status = coordinator.status(HarnessId::Grok);
        assert_eq!(status.policy, zeron_proto::HarnessUpdatePolicy::Notify);
        assert_eq!(status.phase, HarnessUpdatePhase::Available);
        assert!(!status.can_apply);
        assert_eq!(status.manual_command.as_deref(), Some("grok update"));
        assert_eq!(
            std::fs::read_to_string(temp.path().join("version")).unwrap(),
            "1.0.0\n"
        );

        coordinator.dismiss(HarnessId::Grok, None);
        coordinator.check_one(HarnessId::Grok).await.unwrap();
        assert_eq!(
            coordinator.status(HarnessId::Grok).phase,
            HarnessUpdatePhase::Current
        );

        // The provider was updated outside Piton. The next check reflects it.
        std::fs::write(temp.path().join("version"), "2.0.0\n").unwrap();
        coordinator.check_one(HarnessId::Grok).await.unwrap();
        assert_eq!(
            coordinator
                .status(HarnessId::Grok)
                .installed_version
                .as_deref(),
            Some("2.0.0")
        );
        coordinator.set_policy(HarnessId::Grok, zeron_proto::HarnessUpdatePolicy::Off);
        coordinator.check_all().await;
        assert_eq!(
            coordinator.status(HarnessId::Grok).phase,
            HarnessUpdatePhase::Dormant
        );
        coordinator.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn incompatible_releases_remain_held_back_from_reminders() {
        let temp = tempfile::tempdir().unwrap();
        let (url, _) = policy_server(Some(
            r#"{"policies":[{"harness":"grok","ranges":[{"range":">=1.0.41","status":"broken","reason":"its stream changed"}]}]}"#,
        )).await;
        let coordinator =
            super::HarnessUpdateCoordinator::new(temp.path(), grok_fixture(temp.path()));
        coordinator.set_compatibility_feed(url);
        coordinator.check_one(HarnessId::Grok).await.unwrap();
        let status = coordinator.status(HarnessId::Grok);
        assert_eq!(status.phase, HarnessUpdatePhase::Current);
        assert_eq!(status.latest_version, None);
        assert!(!status.can_apply);
        assert_eq!(status.held_back.unwrap().version, "1.0.41");
        assert!(!temp.path().join("updated").exists());
        coordinator.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shutdown_does_not_wait_for_a_slow_periodic_check() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("grok");
        std::fs::write(&executable, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(executable, HarnessId::Grok)));
        let coordinator = super::HarnessUpdateCoordinator::new(temp.path(), registry);
        let mut watch = coordinator.watch();
        coordinator.start();
        tokio::time::timeout(Duration::from_secs(5), async {
            while coordinator.status(HarnessId::Grok).phase != HarnessUpdatePhase::Checking
                || !super::lock(&coordinator.inner.operation_gates).contains_key(&HarnessId::Grok)
            {
                watch.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        tokio::time::timeout(Duration::from_secs(2), coordinator.shutdown())
            .await
            .expect("shutdown waited for a probe that can take the full command timeout");
    }

    #[cfg(unix)]
    fn check_fixture() -> (tempfile::TempDir, super::HarnessUpdateCoordinator) {
        cli_fixture("node_modules")
    }

    #[cfg(unix)]
    fn cli_fixture(install: &str) -> (tempfile::TempDir, super::HarnessUpdateCoordinator) {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join(install)).unwrap();
        let executable = temp.path().join(install).join("agent");
        std::fs::write(temp.path().join("version"), "1.0.0\n").unwrap();
        std::fs::write(
            &executable,
            r#"#!/bin/sh
root="$(dirname "$0")/.."
case "$1:$2" in
  version:) cat "$root/version" ;;
  update:--check)
    test ! -f "$root/fail-check" || exit 1
    printf '2.0.0\n' ;;
  update:) printf '2.0.0\n' > "$root/version" ;;
  *) exit 2 ;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(executable, HarnessId::Grok)));
        let coordinator = super::HarnessUpdateCoordinator::new(temp.path(), registry);
        (temp, coordinator)
    }

    #[test]
    fn pi_checks_the_active_package_scope() {
        assert!(matches!(
            provider(HarnessId::Pi).latest,
            LatestSource::Npm("@earendil-works/pi-coding-agent")
        ));
    }

    #[test]
    fn muse_is_on_the_build_it_names_not_only_its_release() {
        let output = "Muse Code 1.4.14 (1.4.14-R7309.1)";
        let installed = installed_version(HarnessId::Muse, output).unwrap();
        assert_eq!(installed, "1.4.14-R7309.1");
        assert!(!version_is_newer("1.4.14-R7309.1", &installed));
        assert!(version_is_newer("1.4.14-R7310", &installed));
        assert!(version_is_newer("1.4.15", &installed));
        assert_eq!(
            installed_version(HarnessId::Muse, "Muse Code 1.4.14").as_deref(),
            Some("1.4.14")
        );
        assert_eq!(
            installed_version(HarnessId::Codex, "codex 0.155.1 (x 1.0.0-R2)").as_deref(),
            Some("0.155.1")
        );
    }

    #[test]
    fn opencode_update_check_follows_the_installed_cli_generation() {
        assert_eq!(opencode_release_package("1.18.31"), "opencode-ai");
        assert_eq!(opencode_release_package("2.0.16"), "@opencode/cli");
    }

    #[test]
    fn hermes_checks_report_commit_availability_without_a_version() {
        use super::{UpdateCheck, parse_hermes_update_check};
        assert!(matches!(
            parse_hermes_update_check("→ Fetching from origin...\n✓ Already up to date.\n"),
            Ok(UpdateCheck::Current)
        ));
        for verdict in [
            "⚕ Update available: 1 commit behind origin/main.",
            "☤ Update available: 12 commits behind upstream/main.",
            "⚕ Update available (behind origin/main).",
        ] {
            assert!(matches!(
                parse_hermes_update_check(&format!(
                    "→ Fetching from origin...\n{verdict}\n  Run 'hermes update' to install.\n"
                )),
                Ok(UpdateCheck::Available)
            ));
        }
        for output in [
            "",
            "Hermes 0.20.0",
            "✗ Network error — cannot reach the remote repository.",
        ] {
            assert!(parse_hermes_update_check(output).is_err());
        }
    }

    #[test]
    fn concurrent_publications_never_regress_the_watched_state() {
        let temp = tempfile::tempdir().unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(
            temp.path().join("agent"),
            HarnessId::Grok,
        )));
        let coordinator = super::HarnessUpdateCoordinator::new(temp.path(), registry);
        let mut watch = coordinator.watch();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut previous = 0;
                while !done.load(std::sync::atomic::Ordering::Acquire) {
                    let current = watch.borrow_and_update()[0].checked_at.unwrap_or(0);
                    assert!(
                        current >= previous,
                        "published state regressed: {previous} → {current}"
                    );
                    previous = current;
                    std::thread::yield_now();
                }
            });
            let writers: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        for _ in 0..1000 {
                            coordinator.mutate(HarnessId::Grok, |status| {
                                status.checked_at = Some(status.checked_at.unwrap_or(0) + 1);
                            });
                        }
                    })
                })
                .collect();
            for writer in writers {
                writer.join().unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::Release);
            reader.join().unwrap();
        });
        assert_eq!(coordinator.snapshot()[0].checked_at, Some(4000));
        assert_eq!(*watch.borrow(), coordinator.snapshot());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn toggling_one_agent_leaves_the_others_settled() {
        let (temp, coordinator) = check_fixture();
        let registry = &coordinator.inner.registry;
        registry.register(Arc::new(ExecutableHarness(
            temp.path().join("agent"),
            HarnessId::Codex,
        )));
        for harness in [HarnessId::Grok, HarnessId::Codex] {
            coordinator.mutate(harness, |status| {
                status.phase = HarnessUpdatePhase::Current;
                status.installed_version = Some("1.0.0".into());
            });
        }
        registry.set_enabled(HarnessId::Grok, false).unwrap();
        coordinator.refresh_enabled();
        assert_eq!(
            coordinator.status(HarnessId::Grok).phase,
            HarnessUpdatePhase::Dormant
        );
        for _ in 0..50 {
            tokio::task::yield_now().await;
            assert_eq!(
                coordinator.status(HarnessId::Codex).phase,
                HarnessUpdatePhase::Current
            );
        }
        coordinator.shutdown().await;
    }

    #[test]
    fn concurrent_preferences_persist_the_latest_complete_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let coordinator =
            super::HarnessUpdateCoordinator::new(temp.path(), Arc::new(HarnessRegistry::new()));
        std::thread::scope(|scope| {
            for worker in 0..8 {
                let coordinator = &coordinator;
                scope.spawn(move || {
                    for revision in 0..100 {
                        super::lock(&coordinator.inner.prefs)
                            .dismissed_versions
                            .insert(HarnessId::Codex, format!("{worker}.{revision}.0"));
                        coordinator.persist_preferences();
                        let bytes = std::fs::read(&coordinator.inner.prefs_path).unwrap();
                        serde_json::from_slice::<super::Preferences>(&bytes)
                            .expect("atomic complete JSON");
                    }
                });
            }
        });
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&coordinator.inner.prefs_path).unwrap()).unwrap();
        assert_eq!(
            saved,
            serde_json::to_value(&*super::lock(&coordinator.inner.prefs)).unwrap()
        );
    }

    #[test]
    fn compares_different_width_versions() {
        assert!(version_is_newer("1.2.1", "1.2"));
        assert!(!version_is_newer("1.2.0", "1.2"));
        assert!(!version_is_newer("1.1.9", "1.2.0"));
    }

    #[test]
    fn a_release_outranks_its_prereleases_but_not_build_suffixes() {
        assert!(version_is_newer("2.0.0", "2.0.0-beta.3"));
        assert!(version_is_newer("2.0.0-beta.10", "2.0.0-beta.9"));
        assert!(version_is_newer("2.0.0-rc.1", "2.0.0-beta.9"));
        assert!(version_is_newer("2.0.0-beta", "2.0.0-alpha.4"));
        assert!(version_is_newer("2.0.0-beta.1", "2.0.0-beta"));
        assert!(!version_is_newer("2.0.0-beta.3", "2.0.0"));
        assert!(!version_is_newer("2.0.0-beta.3", "2.0.0-beta.3"));
        assert!(!version_is_newer("2.0.0-rc.1", "2.0.1"));
        assert!(!version_is_newer("1.4.0", "1.4.0-3f2a1c"));
        assert!(!version_is_newer("1.4.0", "1.4.0+build.7"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unknown_claude_channel_clears_stale_release_and_offers_manual_guidance() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("claude");
        std::fs::write(&executable, "#!/bin/sh\ncase $1 in\n --version) echo '2.1.100 (Claude Code)' ;;\n doctor) echo 'Old diagnostic with no channel' ;;\n update) exit 42 ;;\nesac\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(
            executable,
            HarnessId::ClaudeCode,
        )));
        let coordinator = super::HarnessUpdateCoordinator::new(temp.path(), registry);
        coordinator.mutate(HarnessId::ClaudeCode, |status| {
            status.phase = HarnessUpdatePhase::Available;
            status.latest_version = Some("2.1.110".into());
            status.channel = Some("latest".into());
        });
        coordinator.check_one(HarnessId::ClaudeCode).await.unwrap();
        tokio::task::yield_now().await;
        let status = coordinator.status(HarnessId::ClaudeCode);
        assert_eq!(status.phase, HarnessUpdatePhase::ManualActionRequired);
        assert_eq!(status.channel, None);
        assert_eq!(status.latest_version, None);
        assert!(!status.can_apply);
        assert_eq!(status.manual_command.as_deref(), Some("claude update"));
        assert!(
            !coordinator
                .inner
                .registry
                .update_pending(HarnessId::ClaudeCode)
        );
        coordinator.shutdown().await;
    }

    #[test]
    fn codex_is_release_monitored_without_a_guessed_self_update_command() {
        let codex = provider(HarnessId::Codex);
        assert!(matches!(
            codex.latest,
            LatestSource::Github {
                repository: "openai/codex",
                tag_prefix: "rust-v"
            }
        ));
    }

    #[test]
    fn claude_channel_comes_from_vendor_diagnostics() {
        for channel in ["stable", "latest"] {
            let output = format!(
                "Claude Code doctor\nAuto-update channel: {channel}\nNo installation issues found.\n"
            );
            assert_eq!(super::parse_claude_release_channel(&output), Some(channel));
        }
        for output in ["", "Claude 2.1.100", "Auto-update channel: unknown"] {
            assert_eq!(super::parse_claude_release_channel(output), None);
        }
    }

    #[cfg(unix)]
    async fn policy_server(
        body: Option<&'static str>,
    ) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!(
            "http://{}/releases/harness-compatibility.json",
            listener.local_addr().unwrap()
        );
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request).await;
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let (status, body) = match body {
                    Some(body) => ("200 OK", body),
                    None => ("404 Not Found", "{}"),
                };
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            }
        });
        (url, hits)
    }

    #[cfg(unix)]
    fn grok_fixture(temp: &std::path::Path) -> Arc<HarnessRegistry> {
        use std::os::unix::fs::PermissionsExt;
        let executable = temp.join("grok");
        std::fs::write(
            &executable,
            "#!/bin/sh\ncase \"$1:$2\" in\n  version:) echo 'grok 1.0.4 (d846eb93d9) [stable]' ;;\n  update:--check) echo 'A new version of Grok Build is available: 1.0.4 -> 1.0.41 [stable]' ;;\n  update:) echo should-not-run > \"$(dirname \"$0\")/updated\" ;;\n  *) exit 2 ;;\nesac\n",
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(executable, HarnessId::Grok)));
        registry
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_installed_release_known_not_to_work_says_so_and_a_withdrawn_policy_clears() {
        let temp = tempfile::tempdir().unwrap();
        let (url, _) = policy_server(Some(
            r#"{"policies":[{"harness":"grok","recommended":"1.0.3","ranges":[{"range":"=1.0.4","status":"broken"}]}]}"#,
        ))
        .await;
        let coordinator =
            super::HarnessUpdateCoordinator::new(temp.path(), grok_fixture(temp.path()));
        coordinator.set_compatibility_feed(url);
        coordinator.check_one(HarnessId::Grok).await.unwrap();
        let status = coordinator.status(HarnessId::Grok);
        let verdict = status.compatibility.expect("installed release flagged");
        assert_eq!(
            verdict.status,
            zeron_proto::HarnessCompatibilityStatus::Broken
        );
        assert_eq!(verdict.recommended_version.as_deref(), Some("1.0.3"));
        assert_eq!(status.phase, HarnessUpdatePhase::Available);

        let (gone, _) = policy_server(None).await;
        coordinator.set_compatibility_feed(gone);
        coordinator.check_one(HarnessId::Grok).await.unwrap();
        assert_eq!(coordinator.status(HarnessId::Grok).compatibility, None);
        assert!(!temp.path().join(super::COMPATIBILITY_CACHE).exists());
        coordinator.shutdown().await;
    }

    #[test]
    fn hermes_release_channel_verdicts_are_understood() {
        use super::{UpdateCheck, parse_hermes_update_check as parse};
        let current = [
            "→ Update channel: stable\n✓ No newer release: v2026.11.1.",
            "→ Update channel: stable\n✓ Up to date with the latest release (v2026.11.1).",
            "→ Update channel: stable\n→ Holding at this build: v2026.11.1 predates the gateway runtime your sessions use.",
            "→ Update channel: stable\n→ This checkout is newer than the selected release: v2026.10.2.\n  `hermes update` moves it back",
            "⚕ Already up to date.",
        ];
        for output in current {
            assert!(
                matches!(parse(output), Ok(UpdateCheck::Current)),
                "{output}"
            );
        }
        assert!(matches!(
            parse(
                "→ Update channel: stable\n→ Selected release available: v2026.11.2\n  Run `hermes update` to install it."
            ),
            Ok(UpdateCheck::Available)
        ));
        assert!(matches!(
            parse("⚕ Update available: 3 commits behind origin/main."),
            Ok(UpdateCheck::Available)
        ));
        let Err(error) = parse("✗ Not a git repository — cannot check for updates.") else {
            panic!()
        };
        assert!(error.contains("Not a git repository"), "{error}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_probe_sitting_on_a_question_is_stopped() {
        let started = std::time::Instant::now();
        let error = super::run_command_output(
            std::path::Path::new("/bin/sh"),
            &[
                "-c",
                "echo 'Removing old version'; printf 'Proceed? (y/N) '; sleep 60",
            ],
            Duration::from_secs(60),
        )
        .await
        .unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
        assert!(
            error.contains("Proceed? (y/N)") && error.contains("nobody can answer"),
            "{error}"
        );
        let output = super::run_command_output(
            std::path::Path::new("/bin/sh"),
            &["-c", "printf 'Continue? '; sleep 1; echo; echo done"],
            Duration::from_secs(20),
        )
        .await
        .unwrap();
        assert!(output.ends_with("done"), "{output}");
    }

    #[test]
    fn a_failure_says_what_went_wrong_not_where_to_read_more() {
        assert_eq!(
            super::failure_summary(
                "ERROR  The configured global bin directory \"/x\" is not in PATH\nFor help, run: pnpm help add\n"
            )
            .as_deref(),
            Some("ERROR  The configured global bin directory \"/x\" is not in PATH")
        );
        assert_eq!(
            super::failure_summary(
                "npm error code EACCES\nnpm error path /usr/lib/node_modules\nnpm error A complete log of this run can be found in: /h/.npm/_logs/x.log\n"
            )
            .as_deref(),
            Some("npm error path /usr/lib/node_modules")
        );
        assert_eq!(
            super::failure_summary("For help, run: x").as_deref(),
            Some("For help, run: x")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_owners_path_entry_goes_first() {
        let output = super::run_command_output_env(
            std::path::Path::new("/bin/sh"),
            &["-c", "echo \"$PATH\""],
            Duration::from_secs(10),
            &[("PATH", "/owner/bin")],
        )
        .await
        .unwrap();
        assert!(output.starts_with("/owner/bin:"), "{output}");
    }

    #[test]
    fn a_scoop_receipt_is_read_under_either_name() {
        let root = tempfile::tempdir().unwrap();
        let scoop = root.path().join("scoop");
        let current = scoop.join("apps/opencode/current");
        std::fs::create_dir_all(&current).unwrap();
        std::fs::create_dir_all(scoop.join("shims")).unwrap();
        std::fs::create_dir_all(scoop.join("buckets/main/bucket")).unwrap();
        std::fs::write(scoop.join("shims/scoop.cmd"), "").unwrap();
        std::fs::write(
            scoop.join("buckets/main/bucket/opencode.json"),
            r#"{"version":"1.19.5"}"#,
        )
        .unwrap();
        std::fs::write(
            current.join("scoop-install.json"),
            r#"{"bucket":"main","architecture":"64bit"}"#,
        )
        .unwrap();
        let app = super::scoop_app_in(&current.join("opencode.exe")).unwrap();
        assert_eq!(app.latest().as_deref(), Ok("1.19.5"));
        std::fs::write(
            current.join("install.json"),
            r#"{"bucket":"gone","architecture":"64bit"}"#,
        )
        .unwrap();
        assert_eq!(app.latest().as_deref(), Ok("1.19.5"));
        std::fs::remove_file(current.join("scoop-install.json")).unwrap();
        std::fs::write(
            current.join("install.json"),
            r#"{"bucket":"main","architecture":"64bit"}"#,
        )
        .unwrap();
        assert_eq!(app.latest().as_deref(), Ok("1.19.5"));
        std::fs::write(
            current.join("scoop-install.json"),
            r#"{"url":"C:\\scoop\\workspace\\opencode.json","architecture":"64bit"}"#,
        )
        .unwrap();
        assert!(app.latest().unwrap_err().contains("which bucket"));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_system_package_whose_own_check_fails_still_says_who_updates_it() {
        let git = std::path::PathBuf::from("/usr/bin/git");
        if !git.is_file() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(git, HarnessId::Grok)));
        let coordinator = super::HarnessUpdateCoordinator::new(temp.path(), registry);
        coordinator.check_one(HarnessId::Grok).await.unwrap();
        let status = coordinator.status(HarnessId::Grok);
        assert_eq!(status.phase, HarnessUpdatePhase::ManualActionRequired);
        assert_eq!(status.error, None);
        assert!(!status.can_apply);
        assert!(status.manual_command.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_taps_formula_goes_by_its_full_name() {
        let prefix = tempfile::tempdir().unwrap();
        let keg = prefix.path().join("Cellar/opencode/1.4.2");
        std::fs::create_dir_all(keg.join("bin")).unwrap();
        std::fs::create_dir_all(prefix.path().join("bin")).unwrap();
        std::fs::write(keg.join("bin/opencode"), "").unwrap();
        std::fs::write(
            keg.join("INSTALL_RECEIPT.json"),
            r#"{"source":{"tap":"sst/tap"}}"#,
        )
        .unwrap();
        let package = super::homebrew_package(&keg.join("bin/opencode")).unwrap();
        assert_eq!(package.tap.as_deref(), Some("sst/tap"));
        assert_eq!(
            package.upgrade_command(),
            "brew upgrade --formula sst/tap/opencode"
        );
        std::fs::write(
            keg.join("INSTALL_RECEIPT.json"),
            r#"{"source":{"tap":"homebrew/core"}}"#,
        )
        .unwrap();
        assert_eq!(
            super::homebrew_package(&keg.join("bin/opencode"))
                .unwrap()
                .tap,
            None
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn homebrew_proves_it_owns_the_prefix_before_it_is_trusted() {
        use std::os::unix::fs::PermissionsExt;
        let prefix = tempfile::tempdir().unwrap();
        let keg = prefix.path().join("Cellar/grok/1.0.0/bin");
        std::fs::create_dir_all(&keg).unwrap();
        std::fs::create_dir_all(prefix.path().join("bin")).unwrap();
        let grok = keg.join("grok");
        std::fs::write(&grok, "#!/bin/sh\necho 1.0.0\n").unwrap();
        std::fs::set_permissions(&grok, std::fs::Permissions::from_mode(0o755)).unwrap();
        let brew = prefix.path().join("bin/brew");
        std::fs::write(
            &brew,
            "#!/bin/sh\ncase \"$1\" in --prefix) echo /somewhere/else ;; *) exit 1 ;; esac\n",
        )
        .unwrap();
        std::fs::set_permissions(&brew, std::fs::Permissions::from_mode(0o755)).unwrap();
        let registry = Arc::new(HarnessRegistry::new());
        registry.register(Arc::new(ExecutableHarness(grok, HarnessId::Grok)));
        let coordinator = super::HarnessUpdateCoordinator::new(prefix.path(), registry);
        let error = coordinator.check_one(HarnessId::Grok).await.unwrap_err();
        assert!(error.contains("manages /somewhere/else"), "{error}");
        coordinator.shutdown().await;
    }

    #[cfg(unix)]
    #[test]
    fn native_installs_follow_their_own_release_feeds() {
        let home = tempfile::tempdir().unwrap();
        let versions = home.path().join(".local/share/claude/versions");
        std::fs::create_dir_all(&versions).unwrap();
        std::fs::write(versions.join("2.1.318"), "").unwrap();
        std::os::unix::fs::symlink(versions.join("2.1.318"), home.path().join("claude")).unwrap();
        assert!(super::claude_native_install(&home.path().join("claude")));
        assert!(!super::claude_native_install(std::path::Path::new(
            "/opt/homebrew/bin/node"
        )));
        let script = "DOWNLOAD_URL=\"https://downloads.cursor.com/lab/2026.11.05-86047df/${OS}/${ARCH}/agent-cli-package.tar.gz\"";
        assert_eq!(
            super::parse_cursor_release(script).as_deref(),
            Some("2026.11.05-86047df")
        );
        assert!(version_is_newer("2026.11.05-86047df", "2026.08.11-e8db854"));
        assert!(!version_is_newer(
            "2026.11.05-86047df",
            "2026.11.05-86047df"
        ));
        assert!(matches!(
            provider(HarnessId::Cursor).latest,
            LatestSource::Cursor
        ));
    }

    #[cfg(unix)]
    struct MovingHarness(PathBuf);

    #[cfg(unix)]
    #[async_trait]
    impl Harness for MovingHarness {
        fn id(&self) -> HarnessId {
            HarnessId::Grok
        }
        fn display_name(&self) -> &str {
            "Fixture"
        }
        fn supports_steering(&self) -> bool {
            false
        }
        fn steering_mode(&self) -> SteeringMode {
            SteeringMode::TurnBoundary
        }
        fn reasoning_levels(&self) -> &[ReasoningLevel] {
            &[]
        }
        fn executable_path(&self) -> Option<PathBuf> {
            std::fs::read_to_string(&self.0)
                .ok()
                .map(|path| PathBuf::from(path.trim()))
        }
        async fn models(&self) -> Result<Vec<Model>, HarnessError> {
            Ok(Vec::new())
        }
        async fn run(
            &self,
            _request: RunRequest,
            _controls: RunControls,
        ) -> Result<
            futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>,
            HarnessError,
        > {
            Ok(futures::stream::empty().boxed())
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_npm_shim_belongs_to_its_prefixs_npm() {
        let appdata = tempfile::tempdir().unwrap();
        let prefix = appdata.path().join("npm");
        let package = prefix.join(r"node_modules\@openai\codex\bin");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("codex.js"), "").unwrap();
        std::fs::write(
            prefix.join("codex.cmd"),
            "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n",
        )
        .unwrap();
        let owner = super::ownership::package_owner(&prefix.join("codex.cmd"), "@openai/codex");
        let Some(super::ownership::PackageOwner::Npm { prefix: found }) = owner else {
            panic!("{owner:?}")
        };
        assert_eq!(
            std::fs::canonicalize(&found).unwrap(),
            std::fs::canonicalize(&prefix).unwrap()
        );
        assert!(
            !found.to_string_lossy().starts_with(r"\\?\"),
            "{}",
            found.display()
        );
    }
}

#[cfg(test)]
mod winget_tests {
    use super::*;

    #[cfg(windows)]
    const OPENCODE_WINGET_ID: &str = "SST.opencode";

    #[cfg(windows)]
    const PACKAGE: &str = r"C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\SST.opencode_Microsoft.Winget.Source_8wekyb3d8bbwe\opencode.exe";

    #[cfg(windows)]
    #[test]
    fn a_winget_package_is_known_by_its_folder() {
        assert_eq!(
            winget_package(Path::new(PACKAGE)).as_deref(),
            Some(OPENCODE_WINGET_ID)
        );
    }

    #[test]
    fn a_winget_package_id_is_read_off_its_folder() {
        let id = |path: &str| winget_id_in(Path::new(path));
        assert_eq!(
            id("C:/Users/me/AppData/Local/Microsoft/WinGet/Packages/SST.opencode_Microsoft.Winget.Source_8wekyb3d8bbwe/opencode.exe").as_deref(),
            Some("SST.opencode")
        );
        assert_eq!(
            id(r"C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\Anthropic.ClaudeCode_Microsoft.Winget.Source_8wekyb3d8bbwe\claude.exe").as_deref(),
            Some("Anthropic.ClaudeCode")
        );
        assert_eq!(
            id(r"C:\PROGRAM FILES\WINGET\PACKAGES\OpenAI.Codex_Microsoft.Winget.Source_8wekyb3d8bbwe\codex.exe").as_deref(),
            Some("OpenAI.Codex")
        );
        for other in [
            r"C:\Users\me\.opencode\bin\opencode.exe",
            r"C:\Users\me\scoop\apps\opencode\current\opencode.exe",
            r"C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\noid\opencode.exe",
        ] {
            assert_eq!(id(other), None, "{other}");
        }
    }

    #[test]
    fn winget_says_which_release_it_has_and_when_it_has_none() {
        let show = "Found opencode [SST.opencode]\r\nVersion: 1.4.2\r\nPublisher: SST\r\n";
        assert_eq!(parse_winget_show(show).as_deref(), Some("1.4.2"));
        assert_eq!(
            parse_winget_show("Gefunden opencode\nVersion: unbekannt\n"),
            None
        );
    }

    #[test]
    fn winget_is_found_on_path_or_as_its_alias() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        let alias = dir.path().join("Microsoft").join("WindowsApps");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&alias).unwrap();
        let local = dir.path().as_os_str();
        assert_eq!(winget_from(Some(bin.as_os_str()), Some(local)), None);
        std::fs::write(alias.join("winget.exe"), "").unwrap();
        assert_eq!(
            winget_from(Some(bin.as_os_str()), Some(local)),
            Some(alias.join("winget.exe"))
        );
        std::fs::write(bin.join("winget.exe"), "").unwrap();
        assert_eq!(
            winget_from(Some(bin.as_os_str()), Some(local)),
            Some(bin.join("winget.exe"))
        );
    }
}
