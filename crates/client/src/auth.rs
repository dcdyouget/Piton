use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config::AuthTokens;
use crate::error::{ClientError, Result};
use crate::events::{ClientEvent, EventPump};
use crate::lock;

pub const EARLY_REFRESH_SECS: i64 = 60;

pub const PRODUCTION_EDGE_URL: &str = "http://127.0.0.1:1";
pub const WORKOS_CLIENT_ID: &str = "";
pub const WORKOS_API_BASE: &str = "https://api.workos.com";
pub const CALLBACK_SCHEME: &str = "piton";

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 3 <= bytes.len() => match std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                Some(b) => {
                    out.push(b);
                    i += 3;
                    continue;
                }
                None => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn workos_authorize_url(state: &str) -> String {
    format!(
        "{WORKOS_API_BASE}/user_management/authorize?response_type=code&client_id={}&redirect_uri={}&provider=authkit&state={}",
        percent_encode(WORKOS_CLIENT_ID),
        percent_encode(&format!("{CALLBACK_SCHEME}://callback")),
        percent_encode(state),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthCallback {
    Code {
        code: String,
        state: Option<String>,
    },
    Error {
        error: String,
        description: Option<String>,
    },
}

pub fn parse_auth_callback(url: &str) -> Option<AuthCallback> {
    let query = url.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    let mut params = std::collections::HashMap::new();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        params.insert(percent_decode(key), percent_decode(value));
    }
    if let Some(error) = params.remove("error") {
        return Some(AuthCallback::Error {
            error,
            description: params.remove("error_description"),
        });
    }
    let code = params.remove("code").filter(|c| !c.is_empty())?;
    Some(AuthCallback::Code {
        code,
        state: params.remove("state"),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthUser {
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthOrg {
    pub id: String,
    pub organization_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthExchange {
    pub user: AuthUser,
    pub tokens: AuthTokens,
}

pub(crate) fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client")
    })
}

fn endpoint(edge_url: &str, path: &str) -> String {
    format!("{}/{path}", edge_url.trim_end_matches('/'))
}

async fn check(response: reqwest::Response) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let transient = matches!(
        status,
        reqwest::StatusCode::REQUEST_TIMEOUT | reqwest::StatusCode::TOO_MANY_REQUESTS
    );
    if status.is_client_error() && !transient {
        Err(ClientError::Auth(format!("{status}: {body}")))
    } else {
        Err(ClientError::Network(format!("{status}: {body}")))
    }
}

fn net(err: reqwest::Error) -> ClientError {
    ClientError::Network(err.to_string())
}

pub async fn exchange_code(edge_url: &str, code: &str) -> Result<AuthExchange> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Reply {
        user: AuthUser,
        access_token: String,
        refresh_token: String,
    }
    let url = endpoint(edge_url, "auth/exchange");
    let code = code.trim().to_owned();
    crate::runtime::run(async move {
        let response = http()
            .post(url)
            .json(&serde_json::json!({ "code": code }))
            .send()
            .await
            .map_err(net)?;
        let reply: Reply = check(response).await?.json().await.map_err(net)?;
        Ok(AuthExchange {
            user: reply.user,
            tokens: AuthTokens {
                access_token: reply.access_token,
                refresh_token: reply.refresh_token,
            },
        })
    })
    .await
}

pub async fn list_orgs(edge_url: &str, access_token: &str) -> Result<Vec<AuthOrg>> {
    #[derive(Deserialize)]
    struct Reply {
        orgs: Vec<AuthOrg>,
    }
    let url = endpoint(edge_url, "auth/orgs");
    let token = access_token.to_owned();
    crate::runtime::run(async move {
        let response = http()
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        let reply: Reply = check(response).await?.json().await.map_err(net)?;
        Ok(reply.orgs)
    })
    .await
}

pub async fn refresh(
    edge_url: &str,
    refresh_token: &str,
    organization_id: Option<&str>,
) -> Result<AuthTokens> {
    let url = endpoint(edge_url, "auth/refresh");
    let mut body = serde_json::json!({ "refreshToken": refresh_token });
    if let Some(org) = organization_id {
        body["organizationId"] = serde_json::Value::String(org.to_owned());
    }
    crate::runtime::run(async move {
        let response = http().post(url).json(&body).send().await.map_err(net)?;
        check(response).await?.json().await.map_err(net)
    })
    .await
}

pub fn jwt_expiry(jwt: &str) -> Option<i64> {
    let mut segments = jwt.split('.');
    let (_, payload, _) = (segments.next()?, segments.next()?, segments.next()?);
    let bytes = base64url_decode(payload)?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    claims.get("exp")?.as_f64().map(|exp| exp as i64)
}

pub fn jwt_expired(jwt: &str, now_secs: i64) -> bool {
    jwt_expiry(jwt).is_some_and(|exp| now_secs > exp - EARLY_REFRESH_SECS)
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        })
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for &c in input.as_bytes() {
        if c == b'=' {
            break;
        }
        buffer = (buffer << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

enum Mode {
    Demo,
    Link {
        config: piton_link::LinkConfig,
        edge_url: String,
        bearer: String,
        gate: tokio::sync::Mutex<()>,
    },
    StaticBearer {
        bearer: String,
    },
    WorkOs {
        edge_url: String,
        org_id: String,
        tokens: Arc<Mutex<AuthTokens>>,
        refresh_gate: Arc<tokio::sync::Mutex<()>>,
    },
}

pub(crate) struct TokenProvider {
    mode: Mode,
    events: Arc<EventPump>,
    expired: Arc<AtomicBool>,
}

impl TokenProvider {
    pub(crate) fn new(
        credentials: &crate::config::Credentials,
        edge_url: &str,
        events: Arc<EventPump>,
    ) -> Self {
        use crate::config::Credentials;
        let mode = match credentials {
            Credentials::Demo(_) => Mode::Demo,
            Credentials::Link { config, key } => Mode::Link {
                config: config.clone(), edge_url: edge_url.to_owned(), bearer: key.clone(),
                gate: tokio::sync::Mutex::new(()),
            },
            Credentials::Dev { user_id, org_id } => Mode::StaticBearer {
                bearer: if org_id.is_empty() {
                    user_id.clone()
                } else {
                    format!("{user_id}@{org_id}")
                },
            },
            Credentials::WorkOs { org_id, tokens, .. } => Mode::WorkOs {
                edge_url: edge_url.to_owned(),
                org_id: org_id.clone(),
                tokens: Arc::new(Mutex::new(tokens.clone())),
                refresh_gate: Arc::new(tokio::sync::Mutex::new(())),
            },
        };
        Self {
            mode,
            events,
            expired: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn update_tokens(&self, next: AuthTokens) {
        if let Mode::WorkOs { tokens, .. } = &self.mode {
            *lock(tokens) = next;
            self.expired.store(false, Ordering::Release);
        }
    }

    pub(crate) async fn bearer(&self) -> Result<String> {
        match &self.mode {
            Mode::Demo => Err(ClientError::Auth(
                "demo mode has no edge credentials".into(),
            )),
            Mode::StaticBearer { bearer } => Ok(bearer.clone()),
            Mode::Link { config, edge_url, bearer, gate } => {
                // Cached documents remain usable offline. Only network access needs
                // a freshly verified identity; never attach a replacement server to
                // this client's already-open store, including after a reconnect.
                let _guard = gate.lock().await;
                if self.expired.load(Ordering::Acquire) {
                    return Err(ClientError::Auth("Reconnect in Link settings".into()));
                }
                if edge_url != &config.endpoint || config.validate().is_err() {
                    return Err(self.expire_link("Invalid saved link identity"));
                }
                match piton_link::verify(edge_url, bearer).await {
                    Ok(current) if &current == config => Ok(bearer.clone()),
                    Ok(_) => Err(self.expire_link("The server identity changed; reconnect in Link settings")),
                    Err(piton_link::Error::Unavailable) => Err(ClientError::Network("The link server is unavailable".into())),
                    Err(_) => Err(self.expire_link("The link was rejected; reconnect in Link settings")),
                }
            }
            Mode::WorkOs {
                edge_url,
                org_id,
                tokens,
                refresh_gate,
            } => {
                let now = chrono::Utc::now().timestamp();
                let current = lock(tokens).clone();
                if !jwt_expired(&current.access_token, now) {
                    return Ok(current.access_token);
                }
                if self.expired.load(Ordering::Acquire) {
                    return Err(ClientError::Auth("session expired".into()));
                }
                let task = refresh_task(
                    edge_url.clone(),
                    org_id.clone(),
                    tokens.clone(),
                    refresh_gate.clone(),
                    self.events.clone(),
                    self.expired.clone(),
                );
                match crate::runtime::shared().spawn(task).await {
                    Ok(result) => result,
                    Err(err) => Err(ClientError::Auth(format!("token refresh aborted: {err}"))),
                }
            }
        }
    }

    fn expire_link(&self, reason: &str) -> ClientError {
        if !self.expired.swap(true, Ordering::AcqRel) {
            self.events.ordered(ClientEvent::AuthExpired { reason: reason.into() });
        }
        ClientError::Auth(reason.into())
    }
}

async fn refresh_task(
    edge_url: String,
    org_id: String,
    tokens: Arc<Mutex<AuthTokens>>,
    gate: Arc<tokio::sync::Mutex<()>>,
    events: Arc<EventPump>,
    expired: Arc<AtomicBool>,
) -> Result<String> {
    let _gate = gate.lock_owned().await;
    let current = lock(&tokens).clone();
    if !jwt_expired(&current.access_token, chrono::Utc::now().timestamp()) {
        return Ok(current.access_token);
    }
    if expired.load(Ordering::Acquire) {
        return Err(ClientError::Auth("session expired".into()));
    }
    match refresh(&edge_url, &current.refresh_token, Some(&org_id)).await {
        Ok(next) => {
            *lock(&tokens) = next.clone();
            events.ordered(ClientEvent::AuthRefreshed(next.clone()));
            Ok(next.access_token)
        }
        Err(ClientError::Auth(reason)) => {
            if !expired.swap(true, Ordering::AcqRel) {
                events.ordered(ClientEvent::AuthExpired {
                    reason: reason.clone(),
                });
            }
            Err(ClientError::Auth(reason))
        }
        Err(err) => {
            tracing::warn!(error = %err, "token refresh failed; using the stale access token");
            Ok(current.access_token)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decode_handles_edges() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("end%41"), "endA");
        assert_eq!(percent_decode("%aé"), "%aé");
        assert_eq!(percent_decode("%"), "%");
    }

    #[test]
    fn authorize_url_and_callback_round_trip() {
        let url = workos_authorize_url("s t&1");
        assert!(
            url.starts_with("https://api.workos.com/user_management/authorize?response_type=code")
        );
        assert!(url.contains("redirect_uri=piton%3A%2F%2Fcallback"));
        assert!(url.contains("state=s%20t%261"));
        assert_eq!(
            parse_auth_callback("piton://callback?code=abc&state=s%20t%261"),
            Some(AuthCallback::Code {
                code: "abc".into(),
                state: Some("s t&1".into())
            })
        );
        assert!(matches!(
            parse_auth_callback("piton://callback?error=access_denied"),
            Some(AuthCallback::Error { .. })
        ));
        assert_eq!(parse_auth_callback("piton://callback"), None);
    }

    async fn serve_http(
        status: u16,
        body: &'static str,
    ) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let counter = counter.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let _ = socket.read(&mut buf).await;
                    counter.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        (url, hits)
    }

    struct Collect(Mutex<Vec<ClientEvent>>);

    impl crate::events::ClientListener for Collect {
        fn on_event(&self, event: ClientEvent) {
            lock(&self.0).push(event);
        }
    }

    // Run the HTTP development opt-in in a dedicated process, never mutate the
    // environment of the parallel Rust test runner.
    #[test]
    fn piton_link_revalidates_identity_rotation_and_offline_cache() {
        const CHILD: &str = "PITON_CLIENT_LINK_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "auth::tests::piton_link_revalidates_identity_rotation_and_offline_cache", "--nocapture"])
                .env(CHILD, "1").env("PITON_LINK_ALLOW_LOOPBACK_HTTP", "1")
                .status().unwrap();
            assert!(status.success());
            return;
        }
        tokio::runtime::Runtime::new().unwrap().block_on(link_identity_regression());
    }

    async fn link_identity_regression() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use crate::config::Credentials;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let expected = piton_link::LinkConfig {
            endpoint: endpoint.clone(), protocol_version: 1, server_id: "server-a".into(),
            space_id: "stable-space".into(), identity: piton_link::Identity {
                user_id: "stable-user".into(), org_id: "stable-space".into(),
            },
        };
        let state = Arc::new(Mutex::new((200u16, expected.clone())));
        let allowed_key = Arc::new(Mutex::new("test-key-one".to_string()));
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let (server_state, seen) = (state.clone(), requests.clone());
        let server_key = allowed_key.clone();
        let server = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut input = Vec::new();
                loop {
                    let mut part = [0u8; 1024];
                    let n = socket.read(&mut part).await.unwrap();
                    if n == 0 { break; }
                    input.extend_from_slice(&part[..n]);
                    if input.windows(4).any(|w| w == b"\r\n\r\n") { break; }
                }
                let request = String::from_utf8(input).unwrap();
                let authorized = request.lines().any(|line| line.split_once(':').is_some_and(|(name, value)|
                    name.eq_ignore_ascii_case("authorization") && value.trim() == format!("Bearer {}", lock(&server_key).as_str())));
                lock(&seen).push(request);
                let (status, identity) = lock(&server_state).clone();
                let status = if authorized { status } else { 401 };
                // The identity endpoint does not return its own endpoint field.
                let body = serde_json::json!({"protocolVersion": identity.protocol_version,
                    "serverId": identity.server_id, "spaceId": identity.space_id,
                    "identity": identity.identity}).to_string();
                let response = format!("HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        let make = |config: piton_link::LinkConfig, key: &str| {
            let events = Arc::new(Collect(Mutex::new(Vec::new())));
            let pump = EventPump::new(events.clone());
            pump.start(tokio_util::sync::CancellationToken::new());
            let credentials = Credentials::Link { config, key: key.into() };
            (TokenProvider::new(&credentials, &endpoint, pump), events, credentials)
        };
        let (tokens, _, creds) = make(expected.clone(), "test-key-one");
        assert_eq!(creds.user_id(), "stable-user");
        assert_eq!(creds.org_id(), "stable-space");
        assert!(!format!("{creds:?}").contains("test-key-one"));
        assert_eq!(tokens.bearer().await.unwrap(), "test-key-one");
        tokens.update_tokens(AuthTokens { access_token: "other".into(), refresh_token: "other".into() });
        assert_eq!(tokens.bearer().await.unwrap(), "test-key-one");
        *lock(&allowed_key) = "test-key-two".into();
        assert!(matches!(tokens.bearer().await, Err(ClientError::Auth(_))), "rotated-away key is rejected");
        let (rotated, _, rotated_creds) = make(expected.clone(), "test-key-two");
        assert_eq!(rotated.bearer().await.unwrap(), "test-key-two");
        assert_eq!(expected.profile_id(), match &rotated_creds {
            Credentials::Link { config, .. } => config.profile_id(), _ => unreachable!(),
        });
        for field in ["server", "space", "org", "user", "protocol"] {
            let (tokens, events, _) = make(expected.clone(), "test-key-two");
            assert!(tokens.bearer().await.is_ok());
            let mut changed = expected.clone();
            match field {
                "server" => changed.server_id = "replacement-server".into(),
                "space" => changed.space_id = "replacement-space".into(),
                "org" => changed.identity.org_id = "replacement-org".into(),
                "user" => changed.identity.user_id = "replacement-user".into(),
                _ => changed.protocol_version = 2,
            }
            *lock(&state) = (200, changed);
            assert!(matches!(tokens.bearer().await, Err(ClientError::Auth(_))));
            *lock(&state) = (200, expected.clone());
            assert!(matches!(tokens.bearer().await, Err(ClientError::Auth(_))), "no hot identity reattachment");
            tokio::time::timeout(Duration::from_secs(2), async {
                while lock(&events.0).is_empty() { tokio::task::yield_now().await; }
            }).await.unwrap();
            assert_eq!(lock(&events.0).iter().filter(|e| matches!(e, ClientEvent::AuthExpired { .. })).count(), 1);
        }
        let (rejected, _, _) = make(expected.clone(), "test-key-two");
        *lock(&state) = (401, expected.clone());
        assert!(matches!(rejected.bearer().await, Err(ClientError::Auth(_))));
        *lock(&state) = (503, expected.clone());
        assert!(matches!(rotated.bearer().await, Err(ClientError::Network(_))));
        assert!(!rotated.expired.load(Ordering::Acquire));
        *lock(&state) = (200, expected.clone());
        assert_eq!(rotated.bearer().await.unwrap(), "test-key-two", "transient outage permits retry");
        let mut wrong_endpoint = expected.clone();
        wrong_endpoint.endpoint = "https://different.invalid".into();
        let (wrong, _, _) = make(wrong_endpoint, "test-key-two");
        let count = lock(&requests).len();
        assert!(matches!(wrong.bearer().await, Err(ClientError::Auth(_))));
        assert_eq!(lock(&requests).len(), count, "endpoint mismatch must not send credentials");
        for request in lock(&requests).iter() {
            assert_eq!(request.lines().next().unwrap(), "GET /link/identity HTTP/1.1");
            assert!(request.to_ascii_lowercase().contains("authorization: bearer test-key-"));
        }
        server.abort(); let _ = server.await;
        assert!(matches!(rotated.bearer().await, Err(ClientError::Network(_))));
        // Persist an actual registry before recreating an offline linked client.
        let dir = tempfile::tempdir().unwrap();
        let (store, mut registry) = crate::live::LiveBackend::open(dir.path(), "test-phone").unwrap();
        registry.upsert_device(&zeron_proto::Device {
            id: "cached-host".into(), name: "Cached offline host".into(), platform: "macos".into(),
            last_seen_at: None, created_at: None, version: None, cursor_sdk_version: None,
            capabilities: vec![],
        }).unwrap();
        store.save_snapshot(zeron_doc::REGISTRY_DOC_ID, &registry.to_bytes().unwrap()).unwrap();
        drop(store);
        let mut config = crate::config::ClientConfig::new(&endpoint, dir.path());
        config.device_id = "test-phone".into();
        let client = crate::Client::new(config, rotated_creds, Arc::new(crate::events::NullListener)).unwrap();
        client.set_network_online(false);
        assert!(client.workspace().devices.iter().any(|d| d.name == "Cached offline host"));
        client.shutdown();
    }

    fn expired_jwt() -> String {
        "eyJhbGciOiJub25lIn0.eyJleHAiOjEwMDB9.c2ln".to_owned()
    }

    fn provider(edge: &str) -> (TokenProvider, Arc<Collect>) {
        let collect = Arc::new(Collect(Mutex::new(Vec::new())));
        let events = EventPump::new(collect.clone());
        events.start(tokio_util::sync::CancellationToken::new());
        let credentials = crate::config::Credentials::WorkOs {
            user_id: "u".into(),
            org_id: "org_1".into(),
            tokens: AuthTokens {
                access_token: expired_jwt(),
                refresh_token: "r1".into(),
            },
        };
        (TokenProvider::new(&credentials, edge, events), collect)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refresh_is_single_flight_and_reported() {
        let (edge, hits) =
            serve_http(200, r#"{"accessToken":"fresh-access","refreshToken":"r2"}"#).await;
        let (tokens, events) = provider(&edge);
        let tokens = Arc::new(tokens);
        let calls = (0..8).map(|_| {
            let tokens = tokens.clone();
            tokio::spawn(async move { tokens.bearer().await })
        });
        for call in futures::future::join_all(calls).await {
            assert_eq!(call.unwrap().unwrap(), "fresh-access");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1, "single-flight refresh");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(lock(&events.0).iter().any(|e| matches!(
            e,
            ClientEvent::AuthRefreshed(t) if t.refresh_token == "r2"
        )));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rejected_refresh_expires_the_session_once() {
        let (edge, _hits) = serve_http(401, r#"{"error":"invalid_grant"}"#).await;
        let (tokens, events) = provider(&edge);
        assert!(matches!(tokens.bearer().await, Err(ClientError::Auth(_))));
        assert!(matches!(tokens.bearer().await, Err(ClientError::Auth(_))));
        tokio::time::sleep(Duration::from_millis(100)).await;
        let expired = lock(&events.0)
            .iter()
            .filter(|e| matches!(e, ClientEvent::AuthExpired { .. }))
            .count();
        assert_eq!(expired, 1);
        tokens.update_tokens(AuthTokens {
            access_token: "x.y.z".into(),
            refresh_token: "r9".into(),
        });
        assert_eq!(tokens.bearer().await.unwrap(), "x.y.z");
    }

    #[tokio::test]
    async fn dev_bearer_is_user_at_org() {
        let events = EventPump::new(Arc::new(crate::events::NullListener));
        let credentials = crate::config::Credentials::Dev {
            user_id: "wing".into(),
            org_id: "acme".into(),
        };
        let tokens = TokenProvider::new(&credentials, "http://unused", events);
        assert_eq!(tokens.bearer().await.unwrap(), "wing@acme");
    }

    #[test]
    fn jwt_expiry_reads_the_exp_claim() {
        let jwt = "eyJhbGciOiJub25lIn0.eyJleHAiOjEwMDB9.c2ln";
        assert_eq!(jwt_expiry(jwt), Some(1000));
        assert!(jwt_expired(jwt, 1000 - EARLY_REFRESH_SECS + 1));
        assert!(!jwt_expired(jwt, 900));
        assert!(!jwt_expired("not-a-jwt", i64::MAX));
    }
}
