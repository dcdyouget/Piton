//! Installed Piton build information. Updates are deliberately manual until
//! Piton has its own signed release channel; this host never fetches a feed.
use std::{cell::RefCell, rc::Rc};

use serde_json::json;
use zgx_desktop::WindowContext;
use zgx_script::{ScriptHost, Shared, Value};

use crate::engine;

pub const APP_VERSION: &str = env!("PITON_APP_VERSION");

#[derive(Default)]
struct About {
    engine_version: RefCell<Option<String>>,
    engine_build: RefCell<Option<String>>,
    shared: RefCell<Vec<Shared>>,
}

thread_local! {
    static ABOUT: Rc<About> = Rc::default();
}

/// No staged package is applied when Piton quits.
pub fn install_on_quit() {}

pub fn install(cx: &mut WindowContext, host: &ScriptHost) {
    engine::install(cx);
    let about = ABOUT.with(Rc::clone);
    if about.shared.borrow().is_empty() {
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
    about.shared.borrow_mut().push(host.shared("about", about.value()));
    // Keep old template calls safe without offering the upstream updater.
    host.async_action("about.check", |_| async { Err("manual_install".to_string()) });
    host.async_action("about.apply", |_| async { Err("manual_install".to_string()) });
    host.action("about.channel", |_| {});
}

impl About {
    fn value(&self) -> Value {
        let mut fields = vec![
            ("app_version", Value::from(APP_VERSION)),
            ("app_build", Value::from(app_build().as_str())),
            ("available", Value::Bool(false)),
            ("self_updating", Value::Bool(false)),
            ("channels", Value::Bool(false)),
            ("switch", Value::Bool(false)),
            ("flow", Value::from("manual")),
            ("manual_install", Value::Bool(true)),
            ("note", Value::from("Install Piton updates manually from a trusted Piton release.")),
        ];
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
