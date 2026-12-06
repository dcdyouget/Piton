//! Local application updates for installed Piton desktops.
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::OnceLock,
};

use serde_json::json;
use zeron_update::{InstallKind, Updater, desktop::STABLE_CATALOG};
use zgx_desktop::{WindowContext, WindowFactory};
use zgx_script::{ScriptHost, Shared, Value};

use crate::engine;

pub const APP_VERSION: &str = env!("PITON_APP_VERSION");

#[derive(Default)]
struct About {
    engine_version: RefCell<Option<String>>,
    engine_build: RefCell<Option<String>>,
    shared: RefCell<Vec<Shared>>,
    desktop: RefCell<Option<Rc<Desktop>>>,
}

thread_local! {
    static ABOUT: Rc<About> = Rc::default();
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("piton-update")
            .enable_all()
            .build()
            .expect("the update runtime")
    })
}

async fn on_runtime<T: Send + 'static>(
    work: impl Future<Output = Result<T, String>> + Send + 'static,
) -> Result<T, String> {
    let (tx, mut rx) = zgx::task::latest();
    runtime().spawn(async move {
        tx.send(work.await);
    });
    rx.recv().await.ok_or("The update task stopped.")?
}

enum Flow {
    Idle,
    Downloading(String),
    Ready {
        version: String,
        staged: PathBuf,
        notice: Option<&'static str>,
    },
    Failed {
        version: String,
        message: String,
    },
    Installing(String),
    Restarting,
}

struct Desktop {
    install: InstallKind,
    data_dir: PathBuf,
    checker: Updater,
    blocker: RefCell<Option<String>>,
    checking: Cell<bool>,
    flow: RefCell<Flow>,
    // Keep the old supervisor paused until the new executable takes over.
    stopped: RefCell<Option<engine::PausedEngine>>,
}

impl Desktop {
    fn start() -> Option<Rc<Self>> {
        let install = zeron_update::detect_install();
        if !cfg!(all(feature = "beta", any(target_os = "macos", windows)))
            || !install.supports_desktop_update()
        {
            return None;
        }
        let data_dir = engine::data_dir()?;
        zeron_update::channel::set_data_dir(&data_dir);
        let checker = {
            let _runtime = runtime().enter();
            Updater::spawn_desktop(STABLE_CATALOG.into())
        };
        let mut statuses = checker.watch();
        let (tx, mut changes) = zgx::task::latest();
        runtime().spawn(async move { while statuses.changed().await.is_ok() && tx.send(()) {} });
        engine::get().spawn(async move {
            while changes.recv().await.is_some() {
                publish();
            }
        });
        let blocker = install
            .desktop_update_blocker()
            .map(|reason| reason.to_string());
        Some(Rc::new(Self {
            install,
            blocker: RefCell::new(blocker),
            data_dir,
            checker,
            checking: Cell::new(false),
            flow: RefCell::new(Flow::Idle),
            stopped: RefCell::default(),
        }))
    }

    async fn check(&self) -> Result<Value, String> {
        if self.checking.replace(true) {
            return Ok(Value::Nil);
        }
        publish();
        let checker = self.checker.clone();
        let result =
            on_runtime(async move { checker.check().await.map_err(|e| format!("{e:#}")) }).await;
        self.checking.set(false);
        publish();
        result.map(|_| Value::Nil)
    }

    async fn download(&self) -> Result<Value, String> {
        if !matches!(*self.flow.borrow(), Flow::Idle | Flow::Failed { .. }) {
            return Err("An update is already in progress.".into());
        }
        let status = self.checker.watch().borrow().clone();
        let version = status
            .latest_version
            .filter(|_| status.update_available && status.held.is_none())
            .ok_or("No update is available.")?;
        *self.flow.borrow_mut() = Flow::Downloading(version.clone());
        publish();
        let install = self.install.clone();
        let data_dir = self.data_dir.clone();
        let result = on_runtime(async move {
            zeron_update::desktop::stage_offer(STABLE_CATALOG, &data_dir, &install)
                .await
                .map_err(|e| format!("{e:#}"))
        })
        .await;
        match result {
            Ok((version, staged)) => {
                *self.flow.borrow_mut() = Flow::Ready {
                    version,
                    staged,
                    notice: None,
                };
                publish();
                Ok(Value::Nil)
            }
            Err(message) => self.failed(version, message),
        }
    }

    async fn restart(&self, windows: &WindowFactory) -> Result<Value, String> {
        let (version, staged) = match &*self.flow.borrow() {
            Flow::Ready {
                version, staged, ..
            } => (version.clone(), staged.clone()),
            _ => return Err("The update is not ready.".into()),
        };

        *self.flow.borrow_mut() = Flow::Installing(version.clone());
        publish();
        let pause = async {
            let pause = engine::get().pause_supervision()?;
            pause.stop_when_idle().await?;
            Ok::<_, String>(pause)
        }
        .await;
        let pause = match pause {
            Ok(pause) => pause,
            Err(error) => {
                let notice = if error.contains("link_busy") {
                    "busy"
                } else {
                    "stop_failed"
                };
                *self.flow.borrow_mut() = Flow::Ready {
                    version,
                    staged,
                    notice: Some(notice),
                };
                publish();
                return Err(notice.into());
            }
        };
        // Keep the final swap on the event loop. A concurrent window-close cannot
        // terminate the process half-way through committing the installation.
        if let Err(error) = self.commit(&staged) {
            self.install.discard_staged(&staged, &self.data_dir);
            return self.failed(version, error);
        }
        *self.stopped.borrow_mut() = Some(pause);
        *self.flow.borrow_mut() = Flow::Restarting;
        windows.quit();
        Ok(Value::Nil)
    }

    fn commit(&self, staged: &std::path::Path) -> Result<(), String> {
        // The CLI is another potential engine launcher during the swap.
        let lock = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.data_dir.join("engine.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| e.to_string())?;
        self.install
            .apply_desktop(staged, true)
            .map_err(|e| format!("{e:#}"))
    }

    fn failed(&self, version: String, message: String) -> Result<Value, String> {
        *self.flow.borrow_mut() = Flow::Failed {
            version,
            message: message.clone(),
        };
        publish();
        Err(message)
    }

    fn fields(&self, fields: &mut Vec<(&'static str, Value)>) {
        let status = self.checker.watch().borrow().clone();
        fields.push(("checking", Value::Bool(self.checking.get())));
        fields.push(("available", Value::Bool(status.update_available)));
        for (key, value) in [
            ("latest", status.latest_version),
            ("error", status.error),
            ("held", status.held),
        ] {
            if let Some(value) = value {
                fields.push((key, Value::from(value.as_str())));
            }
        }
        if let Some(at) = status.checked_at {
            fields.push(("checked_at", Value::from(at as f64)));
        }
        let flow = self.flow.borrow();
        let (name, version) = match &*flow {
            Flow::Idle => ("idle", None),
            Flow::Downloading(v) => ("downloading", Some(v)),
            Flow::Ready {
                version, notice, ..
            } => {
                if let Some(reason) = notice {
                    fields.push(("notice", Value::from(*reason)));
                }
                ("ready", Some(version))
            }
            Flow::Installing(v) => ("installing", Some(v)),
            Flow::Failed { version, message } => {
                fields.push(("flow_error", Value::from(message.as_str())));
                ("failed", Some(version))
            }
            Flow::Restarting => ("installed", None),
        };
        fields.push(("flow", Value::from(name)));
        if let Some(v) = version {
            fields.push(("flow_version", Value::from(v.as_str())));
        }
    }
}

pub fn after_quit() {
    ABOUT.with(|a| {
        if let Some(desktop) = a.desktop.borrow().as_ref()
            && let Flow::Ready { staged, .. } = &*desktop.flow.borrow()
        {
            desktop.install.discard_staged(staged, &desktop.data_dir);
        }
    });
}

pub fn restarting() -> bool {
    ABOUT.with(|a| {
        a.desktop
            .borrow()
            .as_ref()
            .is_some_and(|d| d.stopped.borrow().is_some())
    })
}

fn publish() {
    ABOUT.with(|a| a.publish());
}

pub fn install(cx: &mut WindowContext, host: &ScriptHost) {
    engine::install(cx);
    let about = ABOUT.with(Rc::clone);
    if about.shared.borrow().is_empty() {
        *about.desktop.borrow_mut() = Desktop::start();
        let weak = Rc::downgrade(&about);
        engine::get().on_connect(move |rpc| {
            let Some(about) = weak.upgrade() else { return };
            let rpc = rpc.clone();
            engine::get().spawn(async move {
                if let Ok(info) = rpc.call("EngineInfo", json!({})).await {
                    let version = info["version"].as_str().map(String::from);
                    crate::errors::set_engine_version(version.clone());
                    *about.engine_version.borrow_mut() = version;
                    *about.engine_build.borrow_mut() = info["build"].as_str().map(String::from);
                    about.publish();
                }
            });
        });
    }
    about
        .shared
        .borrow_mut()
        .push(host.shared("about", about.value()));
    let desktop = about.desktop.borrow().clone();
    let check = desktop.clone();
    host.async_action("about.check", move |_| {
        let check = check.clone();
        async move { check.ok_or("manual_install")?.check().await }
    });
    let windows = cx.windows.clone();
    host.async_action("about.apply", move |args| {
        let desktop = desktop.clone();
        let windows = windows.clone();
        async move {
            let desktop = desktop.ok_or("manual_install")?;
            if let Some(blocker) = desktop.install.desktop_update_blocker() {
                let reason = blocker.to_string();
                *desktop.blocker.borrow_mut() = Some(reason.clone());
                publish();
                return Err(reason);
            }
            match args.field("action").map(crate::auth::text).as_deref() {
                Some("download") => desktop.download().await,
                Some("restart") => desktop.restart(&windows).await,
                _ => Err("Unknown update action.".into()),
            }
        }
    });
}

impl About {
    fn value(&self) -> Value {
        let mut fields = vec![
            ("app_version", Value::from(APP_VERSION)),
            ("app_build", Value::from(app_build().as_str())),
        ];
        if let Some(desktop) = self.desktop.borrow().as_ref() {
            if let Some(blocker) = desktop.blocker.borrow().as_deref() {
                fields.push(("blocker", Value::from(blocker)));
            }
            fields.push(("self_updating", Value::Bool(true)));
            desktop.fields(&mut fields);
        } else {
            fields.push(("self_updating", Value::Bool(false)));
            fields.push(("available", Value::Bool(false)));
        }
        if let Some(version) = self.engine_version.borrow().as_deref() {
            fields.push(("engine_version", Value::from(version)));
        }
        if let Some(build) = self.engine_build.borrow().as_deref() {
            fields.push(("engine_build", Value::from(build)));
        }
        Value::record(fields)
    }

    fn publish(&self) {
        let value = self.value();
        for shared in self.shared.borrow().iter() {
            shared.set(value.clone());
        }
    }
}

fn app_build() -> String {
    std::env::current_exe()
        .and_then(std::fs::metadata)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or_else(String::new, |d| d.as_secs().to_string())
}
