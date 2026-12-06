#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use zeron_harness::{AcpHarness, Harness, acp_registry as reg};
use zeron_proto::{HarnessId, RegistryAgent};

#[tokio::test]
async fn an_existing_registry_agent_launches_and_is_removed() {
    let root = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("PITON_AGENTS_DIR", root.path());
    }
    let dir = root.path().join("fake-agent");
    let version_dir = dir.join("1.2.3");
    std::fs::create_dir_all(&version_dir).unwrap();
    let program = version_dir.join("agent");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp.sh"),
        &program,
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let record = reg::Record {
        id: "fake-agent".into(),
        name: "Fake Agent".into(),
        version: "1.2.3".into(),
        kind: reg::Kind::Binary,
        description: "Answers in scripts.".into(),
        authors: vec![],
        program,
        args: vec![],
        env: [("FAKE_REGISTRY_ENV".into(), "1".into())].into(),
        icon_svg: None,
        verified: true,
    };
    std::fs::write(dir.join("agent.json"), serde_json::to_vec(&record).unwrap()).unwrap();
    let agent = RegistryAgent::new("fake-agent").unwrap();
    assert!(reg::installed(agent));
    assert_eq!(reg::records().len(), 1);
    let (_, _, env) = reg::launch(agent).unwrap();
    assert_eq!(env, vec![("FAKE_REGISTRY_ENV".to_owned(), "1".to_owned())]);

    let harness = AcpHarness::registry(agent, "Fake Agent");
    assert_eq!(harness.id(), HarnessId::Registry(agent));
    assert_eq!(harness.id().as_str(), "acp.fake-agent");
    assert!(harness.installed());
    let models = harness.models().await.expect("models from the agent");
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["grok-4-fast", "grok-4.5"]);

    reg::remove(agent).unwrap();
    assert!(!reg::installed(agent));
    assert!(!harness.installed());
    assert!(!root.path().join("fake-agent").exists());
}
