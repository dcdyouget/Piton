pub fn run(asked: &serde_json::Value, allowed: &[String]) -> Result<serde_json::Value, String> {
    run_with(asked, allowed, zeron_plugin_guard::commands::github_environment_auth_available(), zeron_plugin_guard::commands::run)
}

fn run_with(
    asked: &serde_json::Value,
    allowed: &[String],
    background_auth_available: bool,
    execute: impl FnOnce(&serde_json::Value, &[String]) -> Result<serde_json::Value, String>,
) -> Result<serde_json::Value, String> {
    if asked["nonInteractiveCredentials"].as_bool() == Some(true)
        && asked["program"].as_str().is_some_and(|name| zeron_plugin_guard::commands::normalized(name) == "gh")
        && !background_auth_available
    {
        return Err("Use Refresh to load GitHub data".into());
    }
    execute(asked, allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn passive_github_skips_execution_but_manual_requests_still_run() {
        let calls = std::cell::Cell::new(0);
        let fake_gh = |_: &serde_json::Value, _: &[String]| {
            calls.set(calls.get() + 1);
            Ok(json!({ "status": 0, "stdout": "fixture" }))
        };
        let allowed = ["gh".into()];
        let passive = json!({ "program": "gh", "args": ["api", "graphql"], "nonInteractiveCredentials": true });
        assert!(run_with(&passive, &allowed, false, fake_gh).is_err());
        assert_eq!(calls.get(), 0);
        assert!(run_with(&passive, &allowed, true, fake_gh).is_ok());
        assert_eq!(calls.get(), 1);
        let manual = json!({ "program": "gh", "args": ["api", "graphql"] });
        assert!(run_with(&manual, &allowed, false, fake_gh).is_ok());
        assert_eq!(calls.get(), 2);
    }
}
