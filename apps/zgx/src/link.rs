//! The optional network link. Configuration changes are engine startup changes.
use crate::{
    auth,
    engine::{self, rpc::Watch},
};
use piton_link::LinkConfig;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};
use zgx_script::{ScriptHost, Shared, Value};

#[derive(Default)]
struct Link {
    config: RefCell<Option<LinkConfig>>,
    outputs: RefCell<Vec<Shared>>,
    watch: RefCell<Option<Watch>>,
    status: Cell<&'static str>,
    error: RefCell<Option<String>>,
    busy: Cell<bool>,
    started: Cell<bool>,
}
thread_local! { static LINK: Rc<Link> = Rc::new(Link::default()); }

pub fn profile_id() -> Option<String> {
    LINK.with(|s| s.config.borrow().as_ref().map(LinkConfig::profile_id))
}
pub fn engine_offline() {
    LINK.with(|s| {
        if !s.busy.get() && s.config.borrow().is_some() {
            s.status.set("offline");
            s.publish();
        }
    });
}

pub fn install(host: &ScriptHost) {
    let link = LINK.with(Rc::clone);
    link.outputs
        .borrow_mut()
        .push(host.shared("piton_link", link.value()));
    if !link.started.replace(true) {
        let initial = link.clone();
        engine::get().spawn(async move {
            if let Err(error) = initial.reload().await {
                initial.fail(error);
            }
        });
        let unavailable = Rc::downgrade(&link);
        engine::get().on_unreachable(move || {
            if let Some(link) = unavailable.upgrade() {
                if !link.busy.get() && link.config.borrow().is_some() {
                    link.status.set("offline");
                    *link.error.borrow_mut() = Some(
                        "Piton engine is unavailable. Restart the application to reconnect.".into(),
                    );
                    link.publish();
                }
            }
        });
        let weak = Rc::downgrade(&link);
        engine::get().on_connect(move |rpc| {
            let Some(link) = weak.upgrade() else { return };
            let rpc = rpc.clone();
            engine::get().spawn(async move {
                if let Err(error) = link.reload().await {
                    link.fail(error);
                    return;
                }
                let weak = Rc::downgrade(&link);
                let watch = rpc.watch("WatchConnectivity", json!({}), move |item| {
                    let Some(link) = weak.upgrade() else { return };
                    if link.busy.get() {
                        return;
                    }
                    link.status.set(if link.config.borrow().is_none() {
                        "disconnected"
                    } else {
                        match item["state"].as_str() {
                            Some("connected") => "connected",
                            Some("reconnecting") => "connecting",
                            _ => "offline",
                        }
                    });
                    link.publish();
                });
                *link.watch.borrow_mut() = Some(watch);
            });
        });
    }
    let state = link.clone();
    host.async_action("link.connect", move |args| {
        let state = state.clone();
        let endpoint = args.field("endpoint").map(auth::text).unwrap_or_default();
        let key = args.field("key").map(auth::text).unwrap_or_default();
        let allowed = crate::plugins::preview::refuse("link.connect");
        async move {
            allowed?;
            state.action(Action::Connect { endpoint, key }).await
        }
    });
    let state = link.clone();
    host.async_action("link.reconnect", move |_| {
        let state = state.clone();
        let allowed = crate::plugins::preview::refuse("link.reconnect");
        async move {
            allowed?;
            state.action(Action::Reconnect).await
        }
    });
    host.async_action("link.disconnect", move |_| {
        let state = link.clone();
        let allowed = crate::plugins::preview::refuse("link.disconnect");
        async move {
            allowed?;
            state.action(Action::Disconnect).await
        }
    });
}

enum Action {
    Connect { endpoint: String, key: String },
    Reconnect,
    Disconnect,
}
struct Busy(Rc<Link>);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.set(false);
    }
}

impl Link {
    fn value(&self) -> Value {
        let config = self.config.borrow();
        Value::record([
            ("busy", Value::Bool(self.busy.get())),
            (
                "status",
                Value::from(if self.status.get().is_empty() {
                    "disconnected"
                } else {
                    self.status.get()
                }),
            ),
            (
                "endpoint",
                config
                    .as_ref()
                    .map_or(Value::Nil, |c| Value::from(c.endpoint.as_str())),
            ),
            (
                "space",
                config
                    .as_ref()
                    .map_or(Value::Nil, |c| Value::from(c.space_id.as_str())),
            ),
            (
                "error",
                self.error
                    .borrow()
                    .as_deref()
                    .map_or(Value::Nil, Value::from),
            ),
        ])
    }
    fn publish(&self) {
        let value = self.value();
        for shared in self.outputs.borrow().iter() {
            shared.set(value.clone());
        }
    }
    fn fail(&self, message: String) {
        self.status.set("error");
        *self.error.borrow_mut() = Some(message);
        self.publish();
    }
    fn data_dir(&self) -> Result<PathBuf, String> {
        engine::data_dir().ok_or_else(|| "Piton engine is unavailable.".into())
    }
    async fn reload(&self) -> Result<(), String> {
        let dir = self.data_dir()?;
        let config = off_thread(move || LinkConfig::load(&dir))
            .await?
            .map_err(|e| e.to_string())?;
        auth::linked(config.as_ref());
        self.error.borrow_mut().take();
        self.status.set(if config.is_some() {
            "offline"
        } else {
            "disconnected"
        });
        *self.config.borrow_mut() = config;
        self.publish();
        Ok(())
    }
    async fn action(self: Rc<Self>, action: Action) -> Result<Value, String> {
        if self.busy.replace(true) {
            return Err("A link change is already in progress.".into());
        }
        let busy = Busy(self.clone());
        self.error.borrow_mut().take();
        self.status.set("connecting");
        self.publish();
        let result = self.change(action).await;
        drop(busy);
        match result {
            Ok(()) => {
                self.publish();
                Ok(Value::Nil)
            }
            Err(error) => {
                self.fail(error.clone());
                Err(error)
            }
        }
    }
    async fn change(&self, action: Action) -> Result<(), String> {
        let dir = self.data_dir()?;
        let read_dir = dir.clone();
        let before = off_thread(move || LinkConfig::load(&read_dir)).await?;
        let before = match before {
            Ok(config) => config,
            Err(_) if matches!(&action, Action::Disconnect) => None,
            Err(error) => return Err(error.to_string()),
        };
        let next = match action {
            Action::Disconnect => None,
            Action::Connect { endpoint, key } => {
                let verified = off_thread(move || {
                    piton_link::verify_blocking(&endpoint, &key).map(|config| (config, key))
                })
                .await?
                .map_err(|e| e.to_string())?;
                if before
                    .as_ref()
                    .is_some_and(|old| old.endpoint == verified.0.endpoint && old != &verified.0)
                {
                    return Err(
                        "The server identity changed. Disconnect before joining a different space."
                            .into(),
                    );
                }
                Some(verified)
            }
            Action::Reconnect => {
                let saved = before
                    .ok_or_else(|| "Enter a server and key to link this device.".to_string())?;
                let read_dir = dir.clone();
                let verified = off_thread(move || {
                    let key = saved.read_key(&read_dir)?;
                    let current = piton_link::verify_blocking(&saved.endpoint, &key)?;
                    if current != saved {
                        return Err(piton_link::Error::InvalidIdentity);
                    }
                    Ok((current, key))
                })
                .await?
                .map_err(|e| e.to_string())?;
                Some(verified)
            }
        };
        // No opened store ever changes identity. Busy engines remain untouched.
        self.status.set("restarting");
        self.publish();
        let pause = engine::get().pause_supervision().map_err(switch_error)?;
        pause.stop_when_idle().await.map_err(switch_error)?;
        let config = next.as_ref().map(|(c, _)| c.clone());
        off_thread(move || {
            // Serialize with startup and every other Piton configuration writer.
            // Even a delayed supervisor spawn cannot open a store during this write.
            std::fs::create_dir_all(&dir).map_err(|_| piton_link::Error::Configuration)?;
            let lock = std::fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .open(dir.join("engine.lock"))
                .map_err(|_| piton_link::Error::Configuration)?;
            lock.try_lock()
                .map_err(|_| piton_link::Error::Configuration)?;
            match next {
                Some((config, key)) => config.save(&dir, &key),
                None => piton_link::disconnect(&dir),
            }
        })
        .await?
        .map_err(|e| e.to_string())?;
        auth::linked(config.as_ref());
        self.status.set(if config.is_some() {
            "restarting"
        } else {
            "disconnected"
        });
        *self.config.borrow_mut() = config;
        // Resume only after the private credential and non-secret startup config are committed.
        drop(pause);
        Ok(())
    }
}

fn switch_error(error: String) -> String {
    if error.contains("link_busy") {
        "Finish active chats and close terminals before changing the link.".into()
    } else {
        "Piton could not stop the engine safely. The saved link was not changed.".into()
    }
}
async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, mut rx) = zgx::task::latest();
    std::thread::spawn(move || tx.send(work()));
    rx.recv()
        .await
        .ok_or_else(|| "The link operation did not complete.".into())
}
