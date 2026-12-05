use zeron_engine::{Engine, EngineConfig, InstanceLock, WorkspaceScope};

pub async fn login(_config: EngineConfig) -> anyhow::Result<()> {
    anyhow::bail!(
        "Piton has no product account login. Open Settings → Link in the macOS app to enter your server domain and key. Provider logins remain in Agent settings."
    );
}

pub async fn logout(config: EngineConfig) -> anyhow::Result<()> {
    std::fs::create_dir_all(&config.data_dir)?;
    let _lock = engine_lock(&config, "disconnect the link")?;
    piton_link::disconnect(&config.data_dir)?;
    println!(
        "Link disconnected. The next engine start opens the original local workspace. All workspace history is retained."
    );
    Ok(())
}

pub async fn status(config: EngineConfig) -> anyhow::Result<()> {
    let auth = Engine::build_auth(&config).await;
    if let Some(error) = auth.startup_error() {
        anyhow::bail!("{error}");
    }
    let next_scope = Engine::initial_workspace_scope(&auth);
    let scope = live_engine_scope(config.ipc_port, &config.data_dir)
        .await
        .unwrap_or(next_scope);
    println!("Data dir: {}", config.data_dir.display());
    println!("Workspace: {scope:?}");
    if let Some(link) = auth.linked() {
        println!("Link:     {}", link.endpoint);
        println!("Space:    {}", link.space_id);
        println!("Identity: saved (network availability has not been checked)");
    } else {
        println!("Link:     disconnected");
    }
    match InstanceLock::holder(&config.data_dir) {
        Some(pid) => println!("Engine:   running (pid {pid})"),
        None => println!("Engine:   not running"),
    }
    Ok(())
}

async fn live_engine_scope(ipc_port: u16, data_dir: &std::path::Path) -> Option<WorkspaceScope> {
    let client = zeron_rpc::connect_ipc(ipc_port, Some(data_dir))
        .await
        .ok()?;
    let value = client
        .call(zeron_rpc::methods::ENGINE_INFO, serde_json::json!({}))
        .await
        .ok()?;
    serde_json::from_value::<zeron_engine::EngineInfo>(value)
        .ok()
        .map(|info| info.workspace_scope)
}

fn engine_lock(config: &EngineConfig, verb: &str) -> anyhow::Result<InstanceLock> {
    InstanceLock::acquire(&config.data_dir).map_err(|err| {
        anyhow::anyhow!(
            "{err}\nCannot {verb} while an engine is running — stop it first \
             (`piton daemon stop`; closing the app leaves its engine running), or use the running UI instead."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config(data_dir: &std::path::Path) -> EngineConfig {
        EngineConfig {
            data_dir: data_dir.to_owned(),
            edge_url: "https://unconfigured.invalid".into(),
            edge_token: None,
            ipc_port: 0,
            default_harness: zeron_engine::HarnessId::Mock,
            org_id: None,
            workos_client_id: None,
        }
    }
    #[test]
    fn disconnect_cannot_switch_a_running_engines_profile() {
        let dir = tempfile::tempdir().unwrap();
        let _engine = InstanceLock::acquire(dir.path()).unwrap();
        let error = engine_lock(&config(dir.path()), "disconnect")
            .unwrap_err()
            .to_string();
        assert!(error.contains("while an engine is running"));
    }
    #[tokio::test]
    async fn an_old_product_session_does_not_select_a_synced_profile() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("session.json"),
            r#"{"refreshToken":"ignored","user":{"id":"old","email":"old@example.com"},"orgId":"old"}"#).unwrap();
        let auth = Engine::build_auth(&config(dir.path())).await;
        assert_eq!(
            Engine::initial_workspace_scope(&auth),
            WorkspaceScope::Local
        );
        logout(config(dir.path())).await.unwrap();
        assert!(dir.path().join("session.json").exists());
    }
}
