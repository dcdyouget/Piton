use crate::{
    catalog::Catalog,
    login::{self, CallbackForwarder, CallbackRoutes, CallbackTunnels},
    mux::{self, BoxIo, Connector},
    peer::Peers,
    signaling,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct PreviewService(Arc<Inner>);
struct Inner {
    catalog: Catalog,
    stop: CancellationToken,
    started: AtomicBool,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    callback_routes: CallbackRoutes,
    callback_tunnels: CallbackTunnels,
    signaling_wake: Arc<tokio::sync::Notify>,
    peers: std::sync::OnceLock<Peers>,
    streams: StreamServices,
    scan_wake: Arc<tokio::sync::Notify>,
}
type StreamServices = Arc<Mutex<Vec<(String, Arc<dyn Connector>)>>>;

#[derive(Clone, Default)]
pub struct Scope {
    pub chats: Vec<(String, PathBuf)>,
    pub terminals: HashMap<String, String>,
    pub reserved_ports: HashSet<u16>,
    pub live: bool,
}
pub type Projects = Arc<dyn Fn() -> Scope + Send + Sync>;

impl PreviewService {
    pub fn new(file: PathBuf, device_id: String, device_name: String) -> anyhow::Result<Self> {
        let signaling_wake = Arc::new(tokio::sync::Notify::new());
        Ok(Self(Arc::new(Inner {
            scan_wake: Arc::new(tokio::sync::Notify::new()),
            catalog: Catalog::open(file, device_id, device_name)?,
            stop: CancellationToken::new(),
            started: AtomicBool::new(false),
            tasks: Mutex::new(Vec::new()),
            callback_routes: CallbackRoutes::notifying(signaling_wake.clone()),
            callback_tunnels: CallbackTunnels::default(),
            signaling_wake,
            peers: std::sync::OnceLock::new(),
            streams: StreamServices::default(),
        })))
    }
    pub fn serve_streams(&self, prefix: &str, handler: Arc<dyn Connector>) {
        let mut streams = self.0.streams.lock().unwrap();
        streams.retain(|(existing, _)| existing != prefix);
        streams.push((prefix.to_owned(), handler));
    }
    pub async fn peer_ready(&self, device: &str) -> bool {
        match self.0.peers.get() {
            Some(peers) => peers.ready(device).await.is_some(),
            None => false,
        }
    }
    pub fn warm_peer(&self, device: &str) {
        let Some(peers) = self.0.peers.get().cloned() else {
            return;
        };
        let device = device.to_owned();
        tokio::spawn(async move {
            if let Err(error) = peers.connect(&device).await {
                tracing::debug!(%error, "direct connection warm-up failed");
            }
        });
    }
    pub async fn open_peer_stream(
        &self,
        device: &str,
        service: &str,
    ) -> anyhow::Result<mux::Stream> {
        let peers = self.0.peers.get().cloned().ok_or_else(|| {
            anyhow::anyhow!("Direct connections to other devices aren't available")
        })?;
        peers.open(device, service, false).await
    }
    pub fn catalog(&self) -> &Catalog {
        &self.0.catalog
    }
    pub fn rescan(&self) {
        self.0.scan_wake.notify_one();
    }
    pub fn callback_routes(&self) -> CallbackRoutes {
        self.0.callback_routes.clone()
    }
    pub async fn open_login_tunnel(
        &self,
        login_id: &str,
        device: &str,
        port: u16,
        lifetime: Duration,
    ) -> anyhow::Result<()> {
        if self.0.callback_tunnels.contains(login_id) {
            return Ok(());
        }
        let peers = self.0.peers.get().cloned().ok_or_else(|| {
            anyhow::anyhow!(
                "Direct connections to other devices aren't available yet — try again in a moment."
            )
        })?;
        let device = device.to_owned();
        let service = login::service_id(login_id);
        let open: login::Opener = Arc::new(move || {
            let (peers, device, service) = (peers.clone(), device.clone(), service.clone());
            Box::pin(
                async move { Ok(Box::new(peers.open(&device, &service, false).await?) as BoxIo) },
            )
        });
        let forwarder = CallbackForwarder::bind(port, lifetime, open).await?;
        self.0.callback_tunnels.insert(login_id, forwarder);
        self.0.signaling_wake.notify_one();
        Ok(())
    }
    pub fn close_login_tunnel(&self, login_id: &str) {
        self.0.callback_tunnels.close(login_id);
    }
    fn signing_in(&self) -> signaling::SigningIn {
        let (routes, tunnels) = (
            self.0.callback_routes.clone(),
            self.0.callback_tunnels.clone(),
        );
        Arc::new(move || routes.any_live() || tunnels.any_live())
    }
    pub async fn start(&self, _projects: Projects, signaling: Option<signaling::Config>) {
        if self.0.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let connector = Arc::new(LocalConnector(
            self.0.callback_routes.clone(),
            self.0.streams.clone(),
        ));
        let (peers, output) = Peers::new(
            self.0.catalog.device_id().into(),
            connector,
            self.0.stop.child_token(),
        );
        let _ = self.0.peers.set(peers.clone());
        // Only terminal streams and explicit Provider callback routes remain.
        // Do not bind a web proxy or discover/publish project HTTP listeners.
        let mut tasks = self.0.tasks.lock().unwrap();
        if let Some(config) = signaling {
            tasks.push(tokio::spawn(signaling::run_signing_in(
                config,
                self.0.catalog.clone(),
                peers,
                output,
                self.0.stop.child_token(),
                self.0.signaling_wake.clone(),
                self.signing_in(),
            )));
        }
    }
    pub fn stop(&self) {
        self.0.stop.cancel();
        self.0.catalog.clear_remote();
    }
    pub async fn shutdown(&self) {
        self.stop();
        let tasks = std::mem::take(&mut *self.0.tasks.lock().unwrap());
        for task in tasks {
            let _ = task.await;
        }
    }
}
struct LocalConnector(CallbackRoutes, StreamServices);
#[async_trait::async_trait]
impl Connector for LocalConnector {
    async fn connect(&self, id: &str) -> anyhow::Result<BoxIo> {
        self.connect_from(None, id).await
    }
    async fn connect_from(&self, peer: Option<&str>, id: &str) -> anyhow::Result<BoxIo> {
        let handler = self
            .1
            .lock()
            .unwrap()
            .iter()
            .find(|(prefix, _)| id.starts_with(prefix.as_str()))
            .map(|(_, handler)| handler.clone());
        if let Some(handler) = handler {
            return handler.connect_from(peer, id).await;
        }
        if let Some(port) = self.0.target(peer, id) {
            return CallbackRoutes::connect(port?).await;
        }
        anyhow::bail!("Web preview streams are unavailable in Piton")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn piton_keeps_terminal_and_provider_callbacks_but_refuses_web_streams() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        struct Terminal;
        #[async_trait::async_trait]
        impl Connector for Terminal {
            async fn connect(&self, _id: &str) -> anyhow::Result<BoxIo> {
                let (socket, mut other) = tokio::io::duplex(32);
                tokio::spawn(async move {
                    other.write_all(b"terminal").await.unwrap();
                });
                Ok(Box::new(socket))
            }
        }
        let callbacks = CallbackRoutes::default();
        let streams: StreamServices =
            Arc::new(Mutex::new(vec![("terminal:".into(), Arc::new(Terminal))]));
        let connector = LocalConnector(callbacks.clone(), streams);
        let mut terminal = connector
            .connect_from(Some("peer"), "terminal:one")
            .await
            .unwrap();
        let mut bytes = Vec::new();
        terminal.read_to_end(&mut bytes).await.unwrap();
        assert_eq!(bytes, b"terminal");
        assert!(
            connector
                .connect_from(Some("peer"), "web-service")
                .await
                .is_err()
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        callbacks.register(
            "oauth",
            listener.local_addr().unwrap().port(),
            "peer",
            Duration::from_secs(30),
        );
        assert!(
            connector
                .connect_from(Some("other-peer"), "agent-login:oauth")
                .await
                .is_err()
        );
        let mut callback = connector
            .connect_from(Some("peer"), "agent-login:oauth")
            .await
            .unwrap();
        let (mut server, _) = listener.accept().await.unwrap();
        callback.write_all(b"callback").await.unwrap();
        let mut bytes = [0; 8];
        server.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"callback");
    }

}
