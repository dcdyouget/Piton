//! agy uses Go's HTTP transport, which reads proxy environment variables but
//! does not read macOS System Configuration like Piton's reqwest clients do.
use std::collections::BTreeMap;

const PROXY_KEYS: [&str; 8] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

/// Resolve the environment after shell defaults and explicit run overrides.
/// Keep it on the child command; never mutate the multithreaded daemon's env.
pub(super) fn apply(
    cmd: &mut crate::process::Command,
    overrides: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let shell: BTreeMap<String, String> = crate::shell_env::proxy_env_defaults()
        .into_iter()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    let inherited: BTreeMap<String, String> = PROXY_KEYS
        .into_iter()
        .filter_map(|key| std::env::var(key).ok().map(|value| (key.into(), value)))
        .collect();
    let child: BTreeMap<String, String> = cmd
        .as_std()
        .get_envs()
        .filter_map(|(key, value)| {
            let key = key.to_str().filter(|key| PROXY_KEYS.contains(key))?;
            // An explicit removal must also suppress system fallback.
            Some((
                key.into(),
                value.and_then(|v| v.to_str()).unwrap_or_default().into(),
            ))
        })
        .collect();
    let mut env = BTreeMap::new();
    overlay(&mut env, &shell);
    overlay(&mut env, &inherited);
    overlay(&mut env, &child);
    overlay(&mut env, overrides);
    add_system_defaults(&mut env, system_proxies);
    expand_all_proxy(&mut env);
    for key in PROXY_KEYS {
        cmd.env_remove(key);
    }
    for (key, value) in &env {
        cmd.env(key, value);
        // Preserve proxy support for tools launched by agy that read lowercase
        // variables (for example curl), with no conflicting alias left behind.
        cmd.env(key.to_ascii_lowercase(), value);
    }
    env
}

// Canonicalize each source separately so a lowercase child override wins over
// an uppercase daemon value. Within one source use Go's uppercase precedence.
fn overlay(target: &mut BTreeMap<String, String>, source: &BTreeMap<String, String>) {
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"] {
        if let Some(value) = source
            .get(key)
            .or_else(|| source.get(&key.to_ascii_lowercase()))
        {
            target.insert(key.into(), value.clone());
        }
    }
}

fn expand_all_proxy(env: &mut BTreeMap<String, String>) {
    let Some(all) = env.get("ALL_PROXY").cloned() else {
        return;
    };
    if reqwest::Url::parse(&all)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "socks5" | "socks5h"))
    {
        for key in ["HTTP_PROXY", "HTTPS_PROXY"] {
            env.entry(key.into()).or_insert_with(|| all.clone());
        }
    }
}

fn add_system_defaults(
    env: &mut BTreeMap<String, String>,
    system: impl FnOnce() -> BTreeMap<String, String>,
) {
    // Explicit routing, including an empty value, takes priority as a whole.
    // Otherwise an inherited ALL_PROXY could be shadowed by system HTTPS_PROXY.
    if PROXY_KEYS
        .iter()
        .filter(|key| !key.eq_ignore_ascii_case("no_proxy"))
        .any(|key| env.contains_key(*key))
    {
        return;
    }
    let mut system = system();
    if env.contains_key("NO_PROXY") || env.contains_key("no_proxy") {
        system.remove("NO_PROXY");
    }
    env.extend(system);
}

pub(super) fn client_builder(
    env: &BTreeMap<String, String>,
) -> Result<reqwest::ClientBuilder, reqwest::Error> {
    if !PROXY_KEYS.iter().any(|key| env.contains_key(*key)) {
        return Ok(reqwest::Client::builder());
    }
    // reqwest's automatic matcher reads the daemon environment, not the child's.
    let mut env = env.clone();
    expand_all_proxy(&mut env);
    let value = |upper: &str, lower: &str| {
        env.get(upper)
            .or_else(|| env.get(lower))
            .filter(|value| !value.trim().is_empty())
    };
    let no_proxy =
        value("NO_PROXY", "no_proxy").and_then(|value| reqwest::NoProxy::from_string(value));
    let mut builder = reqwest::Client::builder().no_proxy();
    if let Some(url) = value("HTTP_PROXY", "http_proxy") {
        builder = builder.proxy(reqwest::Proxy::http(url)?.no_proxy(no_proxy.clone()));
    }
    if let Some(url) = value("HTTPS_PROXY", "https_proxy") {
        builder = builder.proxy(reqwest::Proxy::https(url)?.no_proxy(no_proxy));
    }
    Ok(builder)
}

#[cfg(not(target_os = "macos"))]
fn system_proxies() -> BTreeMap<String, String> {
    BTreeMap::new()
}

#[cfg(target_os = "macos")]
fn system_proxies() -> BTreeMap<String, String> {
    use system_configuration::core_foundation::{
        array::CFArray, number::CFNumber, string::CFString,
    };
    use system_configuration::dynamic_store::SCDynamicStoreBuilder;
    let mut env = BTreeMap::new();
    let Some(store) = SCDynamicStoreBuilder::new("piton-antigravity-proxy").build() else {
        return env;
    };
    let Some(settings) = store.get_proxies() else {
        return env;
    };
    let number = |key: &str| {
        settings
            .find(CFString::new(key))
            .and_then(|value| value.downcast::<CFNumber>())
            .and_then(|value| value.to_i64())
    };
    for (prefix, key) in [
        ("HTTP", "HTTP_PROXY"),
        ("HTTPS", "HTTPS_PROXY"),
        ("SOCKS", "ALL_PROXY"),
    ] {
        if number(&format!("{prefix}Enable")) != Some(1) {
            continue;
        }
        let host = settings
            .find(CFString::new(&format!("{prefix}Proxy")))
            .and_then(|value| value.downcast::<CFString>())
            .map(|value| value.to_string());
        if let (Some(host), Some(port)) = (host, number(&format!("{prefix}Port"))) {
            if host.is_empty() || !(1..=65535).contains(&port) {
                continue;
            }
            let host = if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]")
            } else {
                host
            };
            // HTTPSProxy is an HTTP CONNECT proxy, not an HTTPS proxy server.
            let scheme = if prefix == "SOCKS" { "socks5h" } else { "http" };
            env.insert(key.into(), format!("{scheme}://{host}:{port}"));
        }
    }
    if !env.is_empty() {
        let mut bypass = vec!["localhost".into(), "127.0.0.1".into(), "::1".into()];
        if let Some(exceptions) = settings
            .find(CFString::new("ExceptionsList"))
            .and_then(|value| value.downcast::<CFArray>())
        {
            for exception in exceptions.iter() {
                use system_configuration::core_foundation::base::{CFType, TCFType};
                let value = unsafe { CFType::wrap_under_get_rule(*exception) };
                if let Some(value) = value.downcast::<CFString>() {
                    let value = value.to_string();
                    if value != "<local>" {
                        bypass.push(value.strip_prefix('*').unwrap_or(&value).to_owned());
                    }
                }
            }
        }
        env.insert("NO_PROXY".into(), bypass.join(","));
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("HTTP_PROXY".into(), "http://127.0.0.1:7890".into()),
            ("HTTPS_PROXY".into(), "http://127.0.0.1:7890".into()),
            ("NO_PROXY".into(), "localhost,127.0.0.1,::1".into()),
        ])
    }

    #[test]
    fn system_proxy_fills_gui_environment_without_overriding_explicit_routing() {
        let mut env = BTreeMap::new();
        add_system_defaults(&mut env, system);
        assert_eq!(env, system());
        for key in ["HTTP_PROXY", "https_proxy", "ALL_PROXY"] {
            for value in ["http://custom:8080", ""] {
                let mut env = BTreeMap::from([(key.into(), value.into())]);
                let before = env.clone();
                add_system_defaults(&mut env, || panic!("must not query system settings"));
                assert_eq!(env, before);
            }
        }
        let mut env = BTreeMap::from([("no_proxy".into(), "private.example".into())]);
        add_system_defaults(&mut env, system);
        assert!(!env.contains_key("NO_PROXY"));
        assert_eq!(env["no_proxy"], "private.example");
        assert!(env.contains_key("HTTPS_PROXY"));
    }

    #[test]
    fn explicit_lowercase_override_wins_and_all_proxy_supplies_go_routes() {
        let mut env = BTreeMap::from([("HTTPS_PROXY".into(), "http://daemon:8080".into())]);
        overlay(
            &mut env,
            &BTreeMap::from([
                ("https_proxy".into(), "http://run:8080".into()),
                ("all_proxy".into(), "socks5h://127.0.0.1:1080".into()),
            ]),
        );
        expand_all_proxy(&mut env);
        assert_eq!(env["HTTPS_PROXY"], "http://run:8080");
        assert_eq!(env["HTTP_PROXY"], "socks5h://127.0.0.1:1080");
        env.insert("HTTP_PROXY".into(), String::new());
        expand_all_proxy(&mut env);
        assert_eq!(env["HTTP_PROXY"], "");
    }

    #[test]
    fn child_and_relay_receive_the_same_explicit_environment() {
        let mut cmd = crate::process::Command::new("unused-test-program");
        cmd.env("HTTPS_PROXY", "http://shell:8080");
        let overrides = BTreeMap::from([
            ("https_proxy".into(), "http://run:8080".into()),
            ("no_proxy".into(), "localhost".into()),
        ]);
        crate::apply_run_env(&mut cmd, &overrides);
        let resolved = apply(&mut cmd, &overrides);
        assert_eq!(resolved["HTTPS_PROXY"], "http://run:8080");
        assert_eq!(resolved["NO_PROXY"], "localhost");
        let aliases: Vec<_> = cmd
            .as_std()
            .get_envs()
            .filter(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case("HTTPS_PROXY"))
            .collect();
        assert!(!aliases.is_empty());
        assert!(
            aliases
                .iter()
                .all(|(_, value)| *value == Some(std::ffi::OsStr::new("http://run:8080")))
        );
    }

    #[tokio::test]
    async fn relay_uses_child_proxy_and_respects_no_proxy() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let proxy = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let len = socket.read(&mut request).await.unwrap();
            assert!(
                String::from_utf8_lossy(&request[..len])
                    .starts_with("GET http://proxy-only.invalid/")
            );
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nproxied",
                )
                .await
                .unwrap();
        });
        let mut env = BTreeMap::from([("HTTP_PROXY".into(), format!("http://{addr}"))]);
        let response = client_builder(&env)
            .unwrap()
            .build()
            .unwrap()
            .get("http://proxy-only.invalid/")
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "proxied");
        proxy.await.unwrap();
        let direct = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let direct_addr = direct.local_addr().unwrap();
        env.insert("HTTP_PROXY".into(), "http://127.0.0.1:1".into());
        env.insert("NO_PROXY".into(), "127.0.0.1".into());
        let server = tokio::spawn(async move {
            let (mut socket, _) = direct.accept().await.unwrap();
            let mut buf = [0; 4096];
            socket.read(&mut buf).await.unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\ndirect",
                )
                .await
                .unwrap();
        });
        let response = client_builder(&env)
            .unwrap()
            .build()
            .unwrap()
            .get(format!("http://{direct_addr}/"))
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await
            .unwrap();
        assert_eq!(response.text().await.unwrap(), "direct");
        server.await.unwrap();
    }
}
