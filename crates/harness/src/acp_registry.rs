use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use zeron_proto::RegistryAgent;

use crate::HarnessError;

pub const INDEX_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
pub const ICON_ORIGIN: &str = "https://cdn.agentclientprotocol.com/";

const MAX_INDEX_BYTES: usize = 1024 * 1024;
const MAX_AGENTS: usize = 512;
pub const MAX_ICON_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub distribution: Distribution,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Distribution {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub binary: BTreeMap<String, BinaryTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npx: Option<Package>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uvx: Option<Package>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BinaryTarget {
    pub archive: String,
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub package: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Binary,
    Npx,
    Uvx,
    Own,
}

pub const BUILT_IN: &[(&str, &str)] = &[
    ("claude-acp", "claude-code"),
    ("codex-acp", "codex"),
    ("cursor", "cursor"),
    ("devin", "devin"),
    ("grok-build", "grok"),
    ("opencode", "opencode"),
    ("pi-acp", "pi"),
    ("antigravity-acp", "antigravity"),
];

pub fn built_in(registry_id: &str) -> Option<&'static str> {
    BUILT_IN
        .iter()
        .find(|(id, _)| *id == registry_id)
        .map(|(_, harness)| *harness)
}

pub fn parse_index(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(format!("the registry index is over {} KiB", MAX_INDEX_BYTES / 1024));
    }
    let index: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("the registry index isn't JSON: {e}"))?;
    let agents = index
        .get("agents")
        .and_then(serde_json::Value::as_array)
        .ok_or("the registry index has no agents")?;
    let mut out: Vec<Entry> = Vec::new();
    for raw in agents.iter().take(MAX_AGENTS) {
        let Ok(entry) = serde_json::from_value::<Entry>(raw.clone()) else {
            continue;
        };
        if valid(&entry) && !out.iter().any(|e| e.id == entry.id) {
            out.push(entry);
        }
    }
    Ok(out)
}

fn short(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

pub fn safe_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        let loopback = u.scheme() == "http"
            && matches!(u.host_str(), Some("127.0.0.1" | "localhost"))
            && std::env::var("PITON_ACP_REGISTRY_LOOPBACK").is_ok_and(|v| v == "1");
        (u.scheme() == "https" || loopback)
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

pub fn index_url() -> String {
    std::env::var("PITON_ACP_REGISTRY_URL")
        .ok()
        .filter(|u| safe_url(u))
        .unwrap_or_else(|| INDEX_URL.to_owned())
}

fn env_ok(env: &BTreeMap<String, String>) -> bool {
    env.len() <= 32
        && env.iter().all(|(k, v)| {
            !k.is_empty()
                && k.len() <= 128
                && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && v.len() <= 4096
                && !v.contains('\0')
        })
}

fn args_ok(args: &[String]) -> bool {
    args.len() <= 32 && args.iter().all(|a| a.len() <= 512 && !a.contains('\0'))
}

pub fn npm_pin(spec: &str) -> Option<(&str, &str)> {
    let at = spec.rfind('@').filter(|&at| at > 0)?;
    let (name, version) = (&spec[..at], &spec[at + 1..]);
    let exact = semver::Version::parse(version).is_ok();
    let name_ok = !name.is_empty()
        && name.len() <= 214
        && name
            .trim_start_matches('@')
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        && name.matches('/').count() == usize::from(name.starts_with('@'));
    (exact && name_ok).then_some((name, version))
}

pub fn uv_pin(spec: &str) -> Option<(&str, &str)> {
    let (name, version) = spec.split_once("==").or_else(|| spec.split_once('@'))?;
    let name_ok = !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    let version_ok = !version.is_empty()
        && version.len() <= 64
        && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
    (name_ok && version_ok).then_some((name, version))
}

fn relative_cmd(cmd: &str) -> Option<PathBuf> {
    let cmd = cmd.replace('\\', "/");
    let mut out = PathBuf::new();
    for part in cmd.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    (out.components().count() > 0 && !cmd.starts_with('/')).then_some(out)
}

const PLATFORMS: [&str; 6] = [
    "darwin-aarch64",
    "darwin-x86_64",
    "linux-aarch64",
    "linux-x86_64",
    "windows-aarch64",
    "windows-x86_64",
];

fn valid(e: &Entry) -> bool {
    let d = &e.distribution;
    RegistryAgent::new(&e.id).is_some()
        && !e.id.contains('.')
        && short(&e.name, 80)
        && short(&e.version, 64)
        && e.description.len() <= 600
        && e.authors.len() <= 16
        && e.authors.iter().all(|a| a.len() <= 120)
        && e.license.as_deref().is_none_or(|l| l.len() <= 120)
        && [&e.repository, &e.website, &e.icon]
            .iter()
            .all(|u| u.as_deref().is_none_or(safe_url))
        && (!d.binary.is_empty() || d.npx.is_some() || d.uvx.is_some())
        && d.binary.iter().all(|(platform, t)| {
            PLATFORMS.contains(&platform.as_str())
                && safe_url(&t.archive)
                && relative_cmd(&t.cmd).is_some()
                && args_ok(&t.args)
                && env_ok(&t.env)
                && t.sha256.as_deref().is_none_or(|h| {
                    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
                })
        })
        && d.npx.as_ref().is_none_or(|p| npm_pin(&p.package).is_some() && args_ok(&p.args) && env_ok(&p.env))
        && d.uvx.as_ref().is_none_or(|p| uv_pin(&p.package).is_some() && args_ok(&p.args) && env_ok(&p.env))
}

pub fn platform() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("linux", "x86_64") => "linux-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        ("windows", "x86_64") => "windows-x86_64",
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum Choice<'a> {
    Binary(&'a BinaryTarget),
    Npx(&'a Package),
    Uvx(&'a Package),
}

impl Choice<'_> {
    pub fn kind(&self) -> Kind {
        match self {
            Choice::Binary(_) => Kind::Binary,
            Choice::Npx(_) => Kind::Npx,
            Choice::Uvx(_) => Kind::Uvx,
        }
    }
}

pub fn choose(entry: &Entry) -> Option<Choice<'_>> {
    choose_for(entry, platform())
}

fn choose_for<'a>(entry: &'a Entry, platform: Option<&str>) -> Option<Choice<'a>> {
    let d = &entry.distribution;
    if let Some(platform) = platform {
        let fallback = (platform == "windows-aarch64").then_some("windows-x86_64");
        if let Some(t) = d.binary.get(platform).or_else(|| fallback.and_then(|f| d.binary.get(f))) {
            return Some(Choice::Binary(t));
        }
    }
    d.npx.as_ref().map(Choice::Npx).or_else(|| d.uvx.as_ref().map(Choice::Uvx))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Readiness {
    Ready,
    NeedsNode,
    NeedsUv,
    NoBuild,
}

pub fn readiness(entry: &Entry) -> Readiness {
    match choose(entry) {
        None => Readiness::NoBuild,
        Some(Choice::Binary(_)) => Readiness::Ready,
        Some(Choice::Npx(_)) if crate::adapter_install::find_npm().is_some() => Readiness::Ready,
        Some(Choice::Npx(_)) => Readiness::NeedsNode,
        Some(Choice::Uvx(_)) if find_uv().is_some() => Readiness::Ready,
        Some(Choice::Uvx(_)) => Readiness::NeedsUv,
    }
}

fn find_uv() -> Option<PathBuf> {
    crate::executable::find_on_paths("uv", Vec::new())
}

pub fn checksum(entry: &Entry) -> Option<bool> {
    match choose(entry)? {
        Choice::Binary(t) => Some(t.sha256.is_some()),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_svg: Option<String>,
    #[serde(default)]
    pub verified: bool,
}

static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_agents_root(dir: PathBuf) {
    let _ = ROOT.set(dir);
}

pub fn agents_root() -> Option<PathBuf> {
    let value = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = value("PITON_AGENTS_DIR") {
        return Some(dir);
    }
    if let Some(dir) = ROOT.get() {
        return Some(dir.clone());
    }
    if let Some(dir) = value("PITON_DATA_DIR") {
        return Some(dir.join("agents"));
    }
    crate::adapter_install::adapters_root().and_then(|root| root.parent().map(|p| p.join("agents")))
}

fn agent_dir(agent: RegistryAgent) -> Option<PathBuf> {
    agents_root().map(|root| root.join(agent.registry_id()))
}

pub fn record(agent: RegistryAgent) -> Option<Record> {
    record_in(&agent_dir(agent)?).filter(|r| r.id == agent.registry_id())
}

fn record_in(dir: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(dir.join("agent.json")).ok()?).ok()
}

pub fn records() -> Vec<Record> {
    let Some(root) = agents_root() else {
        return Vec::new();
    };
    let Ok(dirs) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<Record> = dirs
        .filter_map(Result::ok)
        .filter_map(|d| RegistryAgent::new(&d.file_name().to_string_lossy()))
        .filter_map(record)
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn installed(agent: RegistryAgent) -> bool {
    record(agent).is_some_and(|r| r.program.is_file())
}

pub fn launch(agent: RegistryAgent) -> Result<(PathBuf, Vec<String>, Vec<(String, String)>), HarnessError> {
    let record = record(agent).ok_or_else(|| {
        HarnessError::NotInstalled(format!("{} isn't added on this device", agent.registry_id()))
    })?;
    if !record.program.is_file() {
        return Err(HarnessError::NotInstalled(format!(
            "{}'s executable is missing ({}); install it yourself, then reconnect its command",
            record.name,
            record.program.display()
        )));
    }
    let (program, mut args) = match record.kind {
        Kind::Npx => crate::adapter_install::launch_for_entry(&record.program)?,
        Kind::Binary | Kind::Uvx | Kind::Own => (record.program.clone(), Vec::new()),
    };
    args.extend(record.args.iter().cloned());
    let mut env = record.env;
    env.extend(user_env(agent));
    Ok((program, args, env.into_iter().collect()))
}

pub const OWN_PREFIX: &str = "own.";

fn env_file(agent: RegistryAgent) -> Option<PathBuf> {
    agent_dir(agent).map(|d| d.join("env"))
}

pub fn parse_env(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {} isn't KEY=VALUE", n + 1));
        };
        let key = key.trim();
        let valid = !key.is_empty()
            && key.len() <= 128
            && !key.as_bytes()[0].is_ascii_digit()
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid {
            return Err(format!("line {}: {key:?} isn't a variable name", n + 1));
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(value);
        if value.contains('\0') || value.len() > 8192 {
            return Err(format!("line {}: the value can't be used", n + 1));
        }
        out.insert(key.to_owned(), value.to_owned());
    }
    if out.len() > 64 {
        return Err("more variables than an agent takes".into());
    }
    Ok(out)
}

pub fn user_env(agent: RegistryAgent) -> BTreeMap<String, String> {
    env_file(agent)
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|text| parse_env(&text).ok())
        .unwrap_or_default()
}

pub fn env_text(env: &BTreeMap<String, String>) -> String {
    env.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

pub fn set_user_env(agent: RegistryAgent, text: &str) -> Result<BTreeMap<String, String>, HarnessError> {
    let env = parse_env(text).map_err(HarnessError::Install)?;
    record(agent).ok_or_else(|| HarnessError::NotInstalled(format!("{} isn't added on this device", agent.registry_id())))?;
    let file = env_file(agent).ok_or_else(|| HarnessError::Install("no data directory for agents".into()))?;
    if env.is_empty() {
        let _ = std::fs::remove_file(&file);
        return Ok(env);
    }
    let tmp = file.with_extension(format!("tmp-{}", std::process::id()));
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut out = options.open(&tmp)?;
        out.write_all(env_text(&env).as_bytes())?;
        out.sync_all()?;
    }
    std::fs::rename(&tmp, &file)?;
    Ok(env)
}

pub fn own_id(name: &str) -> Option<String> {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug: String = slug.chars().take(48).collect();
    let id = format!("{OWN_PREFIX}{}", slug.trim_end_matches('-'));
    (slug.len() > 0 && RegistryAgent::new(&id).is_some()).then_some(id)
}

pub fn split_command(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = command.chars();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => word.push(chars.next().ok_or("the command ends in \\")?),
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                word.push(chars.next().ok_or("the command ends in \\")?);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, '|' | '&' | ';' | '<' | '>' | '`' | '$') => {
                return Err("a command, not a script: no pipes, redirects or variables".into());
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err("a quote isn't closed".into());
    }
    if started {
        words.push(word);
    }
    if words.is_empty() {
        return Err("no command".into());
    }
    Ok(words)
}

pub fn add_own(name: &str, command: &str, env: &str) -> Result<Record, HarnessError> {
    let name = name.trim();
    if !short(name, 80) {
        return Err(HarnessError::Install("a name is needed".into()));
    }
    let id = own_id(name).ok_or_else(|| HarnessError::Install("the name needs a letter or digit".into()))?;
    let agent = RegistryAgent::new(&id).expect("an own id is a registry id");
    if record(agent).is_some() {
        return Err(HarnessError::Install(format!("there's already an agent called {name}")));
    }
    let env_map = parse_env(env).map_err(HarnessError::Install)?;
    let mut words = split_command(command).map_err(HarnessError::Install)?;
    let first = words.remove(0);
    let expanded = match first.strip_prefix("~/") {
        Some(rest) => crate::executable::home_dir()
            .map(|h| h.join(rest))
            .unwrap_or_else(|| PathBuf::from(&first)),
        None => PathBuf::from(&first),
    };
    let program = if expanded.components().count() > 1 || expanded.is_absolute() {
        expanded
    } else {
        crate::executable::find_on_paths(&first, Vec::new())
            .ok_or_else(|| HarnessError::NotInstalled(format!("{first} isn't on this device's PATH")))?
    };
    if !program.is_file() {
        return Err(HarnessError::NotInstalled(format!("{} isn't on this device", program.display())));
    }
    let dir = agent_dir(agent).ok_or_else(|| HarnessError::Install("no data directory for agents".into()))?;
    std::fs::create_dir_all(&dir)?;
    let record = Record {
        id: id.clone(),
        name: name.to_owned(),
        version: String::new(),
        kind: Kind::Own,
        description: String::new(),
        authors: Vec::new(),
        program,
        args: words,
        env: BTreeMap::new(),
        icon_svg: None,
        verified: false,
    };
    write_record(&dir, &record)?;
    if !env_map.is_empty() {
        set_user_env(agent, env)?;
    }
    Ok(record)
}

pub fn remove(agent: RegistryAgent) -> Result<(), HarnessError> {
    let Some(dir) = agent_dir(agent) else {
        return Ok(());
    };
    let _ = std::fs::remove_file(dir.join("agent.json"));
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => {
            tracing::warn!(target: "zeron_harness::acp_registry", "{} left files behind: {e}", dir.display());
            Ok(())
        }
    }
}

fn write_record(dir: &Path, record: &Record) -> Result<(), HarnessError> {
    let tmp = dir.join(format!(".agent.json.{}", std::process::id()));
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(record).map_err(|e| HarnessError::Install(e.to_string()))?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, dir.join("agent.json"))?;
    Ok(())
}

pub async fn fetch_index(url: &str, etag: Option<&str>) -> Result<(Option<Vec<u8>>, Option<String>), String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(url);
    if let Some(etag) = etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok((None, etag));
    }
    let response = response.error_for_status().map_err(|e| e.to_string())?;
    let bytes = read_capped(response, MAX_INDEX_BYTES).await?;
    Ok((Some(bytes), etag))
}

pub async fn fetch_icon(url: &str) -> Option<String> {
    let test_registry = std::env::var("PITON_ACP_REGISTRY_LOOPBACK").is_ok_and(|v| v == "1");
    if !(url.starts_with(ICON_ORIGIN) || test_registry) || !safe_url(url) {
        return None;
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let bytes = read_capped(response, MAX_ICON_BYTES).await.ok()?;
    let text = String::from_utf8(bytes).ok()?;
    clean_svg(&text)
}

pub fn clean_svg(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let svg = lower.contains("<svg")
        && !["<script", "javascript:", "<foreignobject", " on", "href=\"http", "href='http", "<!entity", "<image"]
            .iter()
            .any(|bad| {
                if *bad == " on" {
                    lower.match_indices(" on").any(|(i, _)| {
                        lower[i + 3..].bytes().take_while(u8::is_ascii_alphabetic).count() > 0
                            && lower[i + 3..].trim_start_matches(|c: char| c.is_ascii_alphabetic()).starts_with('=')
                    })
                } else {
                    lower.contains(bad)
                }
            });
    (svg && text.len() <= MAX_ICON_BYTES).then(|| text.to_owned())
}

async fn read_capped(response: reqwest::Response, max: usize) -> Result<Vec<u8>, String> {
    if response.content_length().is_some_and(|n| n as usize > max) {
        return Err("too large".into());
    }
    let mut body = response.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if out.len() + chunk.len() > max {
            return Err("too large".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> serde_json::Value {
        serde_json::json!({
            "version": "1.0.0",
            "agents": [
                {
                    "id": "gemini", "name": "Gemini CLI", "version": "0.66.0",
                    "description": "Google's official CLI for Gemini", "authors": ["Google"],
                    "license": "Apache-2.0", "license_url": "https://example.com/l",
                    "distribution": { "npx": { "package": "@google/gemini-cli@0.66.0", "args": ["--acp"] } },
                    "icon": "https://cdn.agentclientprotocol.com/registry/v1/latest/gemini.svg"
                },
                {
                    "id": "goose", "name": "goose", "version": "1.57.0", "description": "x",
                    "distribution": { "binary": {
                        "darwin-aarch64": { "archive": "https://github.com/b/g.tar.bz2", "cmd": "./goose", "args": ["acp"], "sha256": "2fbafa227ab28654c47065f1c9ebcd12f527f017e30c08e618bc6fcf363d7935" },
                        "linux-x86_64": { "archive": "https://github.com/b/g.tar.gz", "cmd": "./goose", "args": ["acp"] },
                        "windows-x86_64": { "archive": "https://github.com/b/g.zip", "cmd": "./goose-package\\goose.exe" }
                    } }
                },
                { "id": "fast-agent", "name": "fast-agent", "version": "0.10.1", "description": "y",
                  "distribution": { "uvx": { "package": "fast-agent-acp==0.10.1", "args": ["-x"], "env": { "FAST_AGENT_MODEL": "codexplan" } } } },
                { "id": "Bad", "name": "x", "version": "1", "distribution": { "npx": { "package": "a@1.0.0" } } },
                { "id": "plain-http", "name": "x", "version": "1", "distribution": { "binary": { "linux-x86_64": { "archive": "http://x.dev/a.zip", "cmd": "a" } } } },
                { "id": "unpinned", "name": "x", "version": "1", "distribution": { "npx": { "package": "left-pad@latest" } } },
                { "id": "escapes", "name": "x", "version": "1", "distribution": { "binary": { "linux-x86_64": { "archive": "https://x.dev/a.zip", "cmd": "../../bin/sh" } } } },
                { "id": "no-dist", "name": "x", "version": "1", "distribution": {} },
                { "id": "gemini", "name": "Twice", "version": "1", "distribution": { "npx": { "package": "a@1.0.0" } } },
                "not an object"
            ],
            "extensions": []
        })
    }

    #[test]
    fn the_index_keeps_every_entry_that_holds_up() {
        let entries = parse_index(&serde_json::to_vec(&index()).unwrap()).unwrap();
        let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["gemini", "goose", "fast-agent"]);
        assert_eq!(entries[0].name, "Gemini CLI");
        assert!(parse_index(b"{\"agents\": 3}").is_err());
        assert!(parse_index(&vec![b' '; MAX_INDEX_BYTES + 1]).is_err());
    }

    #[test]
    fn a_device_takes_its_own_build_first_then_npm_then_uv() {
        let entries = parse_index(&serde_json::to_vec(&index()).unwrap()).unwrap();
        let goose = &entries[1];
        assert!(matches!(choose_for(goose, Some("darwin-aarch64")), Some(Choice::Binary(t)) if t.sha256.is_some()));
        assert!(matches!(choose_for(goose, Some("windows-aarch64")), Some(Choice::Binary(t)) if t.archive.ends_with(".zip")));
        assert_eq!(choose_for(goose, Some("linux-aarch64")), None);
        assert!(matches!(choose_for(&entries[0], Some("linux-aarch64")), Some(Choice::Npx(_))));
        assert!(matches!(choose_for(&entries[2], None), Some(Choice::Uvx(p)) if p.env["FAST_AGENT_MODEL"] == "codexplan"));
    }

    #[test]
    fn pins_are_exact_versions() {
        assert_eq!(npm_pin("@google/gemini-cli@0.66.0"), Some(("@google/gemini-cli", "0.66.0")));
        assert_eq!(npm_pin("cline@3.0.74"), Some(("cline", "3.0.74")));
        assert_eq!(npm_pin("cline@^3"), None);
        assert_eq!(npm_pin("cline"), None);
        assert_eq!(npm_pin("../x@1.0.0"), None);
        assert_eq!(uv_pin("fast-agent-acp==0.10.1"), Some(("fast-agent-acp", "0.10.1")));
        assert_eq!(uv_pin("fast-agent-acp>=0.10"), None);
        assert_eq!(uv_pin("minion-code@0.1.44"), Some(("minion-code", "0.1.44")));
    }

    #[test]
    fn environments_and_commands_read_as_a_shell_would() {
        let env = parse_env("# keys\nOPENAI_API_KEY=sk-1\nexport MODEL=\"gpt 5\"\n\n").unwrap();
        assert_eq!(env["OPENAI_API_KEY"], "sk-1");
        assert_eq!(env["MODEL"], "gpt 5");
        assert!(parse_env("not a pair").is_err());
        assert!(parse_env("1X=y").is_err());
        assert_eq!(env_text(&env), "MODEL=gpt 5\nOPENAI_API_KEY=sk-1\n");
        assert_eq!(split_command("~/bin/agent --acp 'a b' c\\ d").unwrap(), ["~/bin/agent", "--acp", "a b", "c d"]);
        assert!(split_command("agent | tee").is_err());
        assert!(split_command("agent 'open").is_err());
        assert_eq!(own_id("Halcyon agent").as_deref(), Some("own.halcyon-agent"));
        assert_eq!(own_id("  ").as_deref(), None);
    }

    #[test]
    fn built_in_agents_are_known_by_their_registry_ids() {
        assert_eq!(built_in("claude-acp"), Some("claude-code"));
        assert_eq!(built_in("grok-build"), Some("grok"));
        assert_eq!(built_in("gemini"), None);
    }

    #[test]
    fn icons_draw_and_do_nothing_else() {
        assert!(clean_svg("<svg viewBox=\"0 0 16 16\"><path fill=\"currentColor\" d=\"M0 0h16v16z\"/></svg>").is_some());
        assert!(clean_svg("<svg><script>alert(1)</script></svg>").is_none());
        assert!(clean_svg("<svg onload=\"x()\"></svg>").is_none());
        assert!(clean_svg("<svg><image href=\"http://x\"/></svg>").is_none());
        assert!(clean_svg("<svg> one two </svg>").is_some());
        assert!(clean_svg("not svg").is_none());
    }

    #[tokio::test]
    async fn icons_come_only_from_the_registrys_cdn_and_small() {
        if std::env::var("PITON_ACP_REGISTRY_LOOPBACK").is_err() {
            assert!(fetch_icon("https://example.com/gemini.svg").await.is_none());
            assert!(fetch_icon("http://cdn.agentclientprotocol.com/registry/v1/latest/gemini.svg").await.is_none());
            assert!(fetch_icon("https://cdn.agentclientprotocol.com.example.com/gemini.svg").await.is_none());
        }
        let big = format!("<svg>{}</svg>", " ".repeat(MAX_ICON_BYTES));
        assert!(clean_svg(&big).is_none());
    }

    #[test]
    fn registry_commands_remain_inside_their_archive() {
        assert_eq!(relative_cmd("./goose-package\\goose.exe"), Some(PathBuf::from("goose-package/goose.exe")));
        assert_eq!(relative_cmd("../sh"), None);
        assert_eq!(relative_cmd("C:/x"), None);
    }
}
