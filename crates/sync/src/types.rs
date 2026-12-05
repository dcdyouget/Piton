use futures::future::BoxFuture;

#[derive(Debug, Clone, thiserror::Error)]
pub enum SyncError {
    #[error("websocket: {0}")]
    WebSocket(String),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("join refused: {0}")]
    JoinRefused(String),
    #[error("loro: {0}")]
    Loro(String),
    #[error("auth: {0}")]
    Auth(String),
    #[error("temporarily unavailable: {0}")]
    TemporarilyUnavailable(String),
    /// The server read the request and refused what it carries (HTTP 400
    /// or 413): sending the same thing again gets the same answer. Holds
    /// the response body.
    #[error("refused: {0}")]
    Refused(String),
    #[error("client is shut down")]
    Closed,
}

pub trait UrlProvider: Send + Sync + 'static {
    /// The endpoint and routing parameters only; credentials belong in request headers.
    fn url(&self) -> BoxFuture<'static, Result<String, SyncError>>;

    /// Resolve fresh credentials for this connection attempt when authentication is needed.
    fn request(&self) -> BoxFuture<'static, Result<crate::dial::WsRequest, SyncError>> {
        let url = self.url();
        Box::pin(async move { crate::dial::request(&url.await?) })
    }
}

pub struct StaticUrl(pub String);

impl StaticUrl {
    pub fn with_bearer(url: impl Into<String>, token: impl Into<String>) -> StaticBearerUrl {
        StaticBearerUrl {
            url: url.into(),
            token: token.into(),
        }
    }
}

pub struct StaticBearerUrl {
    url: String,
    token: String,
}

impl UrlProvider for StaticBearerUrl {
    fn url(&self) -> BoxFuture<'static, Result<String, SyncError>> {
        let url = self.url.clone();
        Box::pin(async move { Ok(url) })
    }

    fn request(&self) -> BoxFuture<'static, Result<crate::dial::WsRequest, SyncError>> {
        let (url, token) = (self.url.clone(), self.token.clone());
        Box::pin(async move { crate::dial::bearer_request(&url, &token) })
    }
}

impl UrlProvider for StaticUrl {
    fn url(&self) -> BoxFuture<'static, Result<String, SyncError>> {
        let url = self.0.clone();
        Box::pin(async move { Ok(url) })
    }
}

#[derive(Debug, Clone, Default)]
pub struct RoomStatsSnapshot {
    pub connected: bool,
    pub synced: bool,
    pub last_pushed_ms: i64,
    pub last_ack_ms: i64,
    pub rejoins: u64,
    pub probes: u64,
    pub full_resyncs: u64,
    pub disconnects: u64,
    pub rejected: u64,
}
