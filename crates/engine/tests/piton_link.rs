//! Tests use temporary Piton roots and never access the user's credentials.
use std::path::Path;
use zeron_engine::{Engine, EngineConfig, EngineProfile};
use zeron_proto::{HarnessId, WorkspaceScope};

fn config(root: &Path) -> EngineConfig {
    EngineConfig {
        data_dir: root.to_owned(),
        edge_url: "https://unconfigured.invalid".into(),
        edge_token: None,
        org_id: None,
        workos_client_id: None,
        default_harness: HarnessId::Mock,
        ipc_port: 0,
    }
}
fn link() -> piton_link::LinkConfig {
    piton_link::LinkConfig {
        endpoint: "https://piton.example".into(),
        protocol_version: 1,
        server_id: "server-1".into(),
        space_id: "space-1".into(),
        identity: piton_link::Identity {
            org_id: "space-1".into(),
            user_id: "space-user".into(),
        },
    }
}
fn save_identity(root: &Path, link: &piton_link::LinkConfig) {
    std::fs::write(root.join("link.json"), serde_json::to_vec(link).unwrap()).unwrap();
}

#[tokio::test]
async fn no_link_is_local_even_without_workos_configuration() {
    let root = tempfile::tempdir().unwrap();
    let config = config(root.path());
    let auth = Engine::build_auth(&config).await;
    let scope = Engine::initial_workspace_scope(&auth);
    assert_eq!(scope, WorkspaceScope::Local);
    assert!(auth.access_token().await.is_err());
    let profile = Engine::resolve_profile(&config, &auth, scope)
        .unwrap()
        .unwrap();
    assert_eq!(profile.store_root(), root.path().join("profiles/local"));
}

#[tokio::test]
async fn linked_profile_opens_offline_without_reading_credentials_or_importing_local_data() {
    let root = tempfile::tempdir().unwrap();
    let config = config(root.path());
    let local = EngineProfile::local(root.path()).unwrap();
    std::fs::create_dir_all(local.store_root()).unwrap();
    std::fs::write(local.store_root().join("sentinel"), b"local history").unwrap();
    save_identity(root.path(), &link());
    let auth = Engine::build_auth(&config).await;
    let scope = Engine::initial_workspace_scope(&auth);
    assert_eq!(scope, WorkspaceScope::Synced);
    assert_eq!(auth.edge_url(), "https://piton.example");
    let linked = Engine::resolve_profile(&config, &auth, scope)
        .unwrap()
        .unwrap();
    assert!(linked.is_linked());
    assert_ne!(linked.store_root(), local.store_root());
    assert!(!linked.store_root().exists());
    assert_eq!(
        std::fs::read(local.store_root().join("sentinel")).unwrap(),
        b"local history"
    );
    // Removing the non-secret selection models a completed disconnect, not token revocation.
    std::fs::remove_file(root.path().join("link.json")).unwrap();
    let next = Engine::build_auth(&config).await;
    let restored = Engine::resolve_profile(&config, &next, Engine::initial_workspace_scope(&next))
        .unwrap()
        .unwrap();
    assert_eq!(restored, local);
    // An already captured auth/store boundary cannot hot-switch when the file changes.
    assert_eq!(
        Engine::resolve_profile(&config, &auth, scope)
            .unwrap()
            .unwrap(),
        linked
    );
}

#[tokio::test]
async fn corrupt_link_does_not_silently_open_local_or_development_profile() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("link.json"), b"invalid").unwrap();
    let config = config(root.path());
    let auth = Engine::build_auth(&config).await;
    assert!(
        Engine::resolve_profile(&config, &auth, Engine::initial_workspace_scope(&auth)).is_err()
    );
    assert!(!root.path().join("profiles").exists());
}

#[test]
fn every_server_has_separate_transcripts_and_attachments() {
    let root = tempfile::tempdir().unwrap();
    let a = link();
    let mut b = a.clone();
    b.endpoint = "https://other.example".into();
    let a = EngineProfile::linked(root.path(), &a);
    let b = EngineProfile::linked(root.path(), &b);
    assert_ne!(a.store_root(), b.store_root());
    assert_ne!(a.uploads_root(), b.uploads_root());
    assert_eq!(a.device_root(), b.device_root());
    assert_eq!(a.scope(), WorkspaceScope::Synced);
}
