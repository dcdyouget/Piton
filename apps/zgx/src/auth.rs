//! Desktop compatibility facade. Piton has no product account or WorkOS flow.
//! Provider OAuth browser helpers remain separate from the optional network link.
use crate::engine;
use std::cell::RefCell;
use zgx_desktop::WindowContext;
use zgx_script::{ScriptHost, Shared, Value};

pub struct Endpoint {
    pub name: &'static str,
    pub edge: String,
    pub client: String,
    pub port: u16,
}

pub fn production() -> Endpoint {
    Endpoint {
        name: "local",
        edge: "http://127.0.0.1:9".into(),
        client: String::new(),
        port: 28641,
    }
}

pub fn endpoint() -> Endpoint {
    let mut endpoint = production();
    if !cfg!(feature = "beta") {
        endpoint.port = 28642;
    }
    endpoint
}

thread_local! {
    static ACCOUNTS: RefCell<Vec<Shared>> = RefCell::default();
    static IDENTITY: RefCell<Option<(String, Option<String>)>> = RefCell::default();
}

fn account_value() -> Value {
    let identity = signed_in();
    Value::record([
        (
            "state",
            Value::from(if identity.is_some() {
                "signed_in"
            } else {
                "signed_out"
            }),
        ),
        ("env", Value::from("piton")),
        ("failure", Value::Nil),
        (
            "organization_id",
            identity
                .as_ref()
                .and_then(|(_, org)| org.as_deref())
                .map_or(Value::Nil, Value::from),
        ),
        (
            "user",
            identity.as_ref().map_or(Value::Nil, |(id, _)| {
                Value::record([
                    ("id", Value::from(id.as_str())),
                    ("email", Value::from("")),
                    ("first_name", Value::from("Piton")),
                ])
            }),
        ),
    ])
}

pub fn install(cx: &mut WindowContext, host: &ScriptHost) {
    engine::install(cx);
    ACCOUNTS.with(|accounts| {
        accounts
            .borrow_mut()
            .push(host.shared("account", account_value()))
    });
}

pub(crate) fn linked(config: Option<&piton_link::LinkConfig>) {
    IDENTITY.with(|id| {
        *id.borrow_mut() =
            config.map(|c| (c.identity.user_id.clone(), Some(c.identity.org_id.clone())))
    });
    let value = account_value();
    ACCOUNTS.with(|accounts| {
        for account in accounts.borrow().iter() {
            account.set(value.clone());
        }
    });
}

pub(crate) fn signed_in() -> Option<(String, Option<String>)> {
    IDENTITY.with(|id| id.borrow().clone())
}

pub fn setup_incomplete(error: &str) -> bool {
    error.contains("setup_incomplete")
}
pub async fn set_up() {
    let _ = engine::get()
        .call_soon("EngineReady", serde_json::json!({}))
        .await;
}
pub async fn after_setup<T, F, Fut>(mut call: F) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let result = call().await;
    if result.as_ref().is_err_and(|error| setup_incomplete(error)) {
        set_up().await;
        call().await
    } else {
        result
    }
}

pub fn text(value: &Value) -> String {
    match value {
        Value::Str(s) => s.to_string(),
        _ => String::new(),
    }
}

pub fn open_sign_in(url: &str) -> std::io::Result<()> {
    if no_browser(url) {
        return Ok(());
    }
    if cfg!(target_os = "macos") && std::env::var_os("PITON_ZGX_PRIVATE_SIGNIN").is_some() {
        return std::process::Command::new("/usr/bin/open")
            .args(["-na", "Google Chrome", "--args", "--incognito", url])
            .spawn()
            .map(|_| ());
    }
    open::that_detached(url)
}

pub fn no_browser(url: &str) -> bool {
    let Some(setting) = crate::dev::smoke_switch("PITON_ZGX_NO_BROWSER") else {
        return false;
    };
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split(['/', '?']).next())
        .unwrap_or("");
    eprintln!("piton-zgx: (not opened: a page on {host})");
    if setting != "1" {
        #[cfg(unix)]
        {
            use std::{io::Write, os::unix::fs::OpenOptionsExt};
            let written = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&setting)
                .and_then(|mut file| file.write_all(url.as_bytes()));
            if let Err(error) = written {
                eprintln!("piton-zgx: the page couldn't be written for the rig: {error}");
            }
        }
    }
    true
}
