//! Hosted GitHub/Vault provisioning is disabled. Repository integration lives
//! in plugins/github.rs and continues to use the user's local GitHub tooling.
use zgx_desktop::WindowContext;
use zgx_script::{ScriptHost, Value};

pub fn install(_cx: &mut WindowContext, host: &ScriptHost) {
    host.shared("github", Value::record([
        ("phase", Value::from("unavailable")),
        ("message", Value::from("Hosted GitHub accounts are not available in Piton.")),
    ]));
}


pub(crate) fn open_page(url: &str) {
    if url.starts_with("https://")
        && !url.chars().any(char::is_control)
        && !crate::auth::no_browser(url)
        && let Err(error) = open::that_detached(url)
    {
        eprintln!("piton-zgx: github: the browser didn't open: {error}");
    }
}
