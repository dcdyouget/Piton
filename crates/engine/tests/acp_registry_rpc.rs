#![cfg(unix)]

use std::path::PathBuf;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeron_engine::EngineCore;
use zeron_proto::HarnessId;
use zeron_rpc::methods;

async fn serve(files: Vec<(String, Vec<u8>)>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let files: Vec<(String, Vec<u8>)> = files
        .into_iter()
        .map(|(p, b)| (p, String::from_utf8(b.clone()).map(|t| t.replace("PORT", &port.to_string()).into_bytes()).unwrap_or(b)))
        .collect();
    unsafe {
        std::env::set_var("PITON_ACP_REGISTRY_URL", format!("http://127.0.0.1:{port}/registry.json"));
    }
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let files = files.clone();
            tokio::spawn(async move {
                let mut buf = vec![0; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let reply = match files.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => {
                        let mut r = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_bytes();
                        r.extend_from_slice(body);
                        r
                    }
                    None => b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec(),
                };
                let _ = socket.write_all(&reply).await;
            });
        }
    });
}

fn find<'a>(list: &'a Value, key: &str, id: &str) -> Option<&'a Value> {
    list.as_array()?.iter().find(|e| e[key] == id)
}

#[tokio::test]
async fn registry_agents_are_discovered_with_passive_updates_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("PITON_ACP_REGISTRY_LOOPBACK", "1");
        std::env::set_var("PITON_AGENTS_DIR", dir.path().join("agents"));
    }
    let platform = zeron_harness::acp_registry::platform().unwrap();
    let index = json!({
        "version": "1.0.0",
        "agents": [
            { "id": "fake-agent", "name": "Fake Agent", "version": "2.0.0", "description": "Answers in scripts.",
              "authors": ["Piton tests <tests@zeron.sh>"], "license": "MIT", "repository": "https://github.com/zeronsh/fake-agent",
              "icon": "http://127.0.0.1:PORT/fake-agent.svg",
              "distribution": { "binary": { platform: { "archive": "http://127.0.0.1:PORT/fake.tar.gz", "cmd": "./agent", "sha256": "0".repeat(64) } } } },
            { "id": "claude-acp", "name": "Claude Agent", "version": "0.99.1", "description": "Built in.",
              "distribution": { "npx": { "package": "@agentclientprotocol/claude-agent-acp@0.99.1" } } }
        ]
    });
    let mut newer = index.clone();
    newer["agents"][0]["version"] = json!("2.1.0");
    serve(vec![
        ("/registry.json".into(), index.to_string().into_bytes()),
        ("/registry-newer.json".into(), newer.to_string().into_bytes()),
        ("/fake-agent.svg".into(), b"<svg viewBox=\"0 0 16 16\"><path fill=\"currentColor\" d=\"M0 0h16v16H0z\"/></svg>".to_vec()),
    ])
    .await;

    // Discover an agent already present on disk without invoking an installer.
    let agent_dir = dir.path().join("agents/fake-agent");
    let program = agent_dir.join("2.0.0/agent");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../harness/tests/fixtures/fake-acp.sh"),
        &program,
    ).unwrap();
    let record: zeron_harness::acp_registry::Record = serde_json::from_value(json!({
        "id": "fake-agent", "name": "Fake Agent", "version": "2.0.0", "kind": "binary",
        "program": program,
        "iconSvg": "<svg viewBox=\"0 0 16 16\"><path d=\"M0 0h16v16H0z\"/></svg>",
        "verified": true
    })).unwrap();
    std::fs::write(agent_dir.join("agent.json"), serde_json::to_vec(&record).unwrap()).unwrap();

    let core = EngineCore::assemble(dir.path(), zeron_engine::registry::default_registry().into(), HarnessId::Mock, None)
        .expect("an isolated engine");
    let client = zeron_rpc::memory_client(core.rpc_service());

    let listed = client.call(methods::LIST_ACP_REGISTRY, json!({ "refresh": true })).await.unwrap();
    assert_eq!(listed["offline"], false, "{listed}");
    let fake = find(&listed["agents"], "id", "fake-agent").expect("listed");
    assert_eq!(fake["kind"], "binary");
    assert_eq!(fake["checksum"], true);
    assert_eq!(fake["readiness"], "ready");
    assert_eq!(fake["host"], "127.0.0.1");
    assert!(fake["icon"].as_str().is_some_and(|i| i.contains("<svg")), "{fake}");
    assert_eq!(fake["added"], "2.0.0");
    assert_eq!(find(&listed["agents"], "id", "claude-acp").unwrap()["builtIn"], "claude-code");
    for method in ["AddAcpAgent", "InstallHarness", "ApplyHarnessUpdate", "CancelHarnessUpdate", "CancelInstall"] {
        let error = client.call(method, json!({ "id": "uninstalled-agent", "harness": "acp.uninstalled-agent" })).await.unwrap_err();
        assert!(matches!(error, zeron_rpc::RpcError::UnknownMethod(ref name) if name == method), "{method}: {error}");
    }
    assert!(!dir.path().join("agents/uninstalled-agent").exists());

    let old = client.call(methods::LIST_HARNESSES, json!({})).await.unwrap();
    assert!(find(&old, "id", "acp.fake-agent").is_none());
    let new = client.call(methods::LIST_HARNESSES, json!({ "includeRegistry": true })).await.unwrap();
    assert!(find(&new, "id", "acp.fake-agent").is_some());
    let models = client
        .call(methods::LIST_MODELS, json!({ "harness": "acp.fake-agent" }))
        .await
        .expect("models");
    let ids: Vec<&str> = models
        .as_array()
        .or_else(|| models["models"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(ids, ["grok-4-fast", "grok-4.5"], "{models}");
    let listed = client.call(methods::LIST_HARNESSES, json!({ "includeRegistry": true })).await.unwrap();
    let after = find(&listed, "id", "acp.fake-agent").expect("still listed");
    assert!(after["icon"].as_str().is_some_and(|i| i.contains("<svg")), "the icon after a run: {after}");

    let statuses = client
        .call(methods::CHECK_HARNESS_UPDATES, json!({ "harness": "acp.fake-agent" }))
        .await
        .unwrap();
    let status = find(&statuses, "harness", "acp.fake-agent").expect("tracked");
    assert_eq!(status["installedVersion"], "2.0.0", "{status}");
    assert_eq!(status["latestVersion"], "2.0.0");
    assert_eq!(status["phase"], "current");
    assert_eq!(status["source"], "managed-by-zeron");
    assert_eq!(status["canApply"], false);
    let url = std::env::var("PITON_ACP_REGISTRY_URL").unwrap();
    unsafe { std::env::set_var("PITON_ACP_REGISTRY_URL", url.replace("registry.json", "registry-newer.json")) };
    client.call(methods::LIST_ACP_REGISTRY, json!({ "refresh": true })).await.unwrap();
    let statuses = client
        .call(methods::CHECK_HARNESS_UPDATES, json!({ "harness": "acp.fake-agent" }))
        .await
        .unwrap();
    let status = find(&statuses, "harness", "acp.fake-agent").unwrap();
    assert_eq!(status["latestVersion"], "2.1.0", "{status}");
    assert_eq!(status["phase"], "available");
    let policy = client
        .call(methods::SET_HARNESS_UPDATE_POLICY, json!({ "harness": "acp.fake-agent", "policy": "auto-when-idle" }))
        .await
        .expect("legacy automatic policy becomes a reminder");
    assert_eq!(policy["policy"], "notify");
    assert_eq!(policy["canApply"], false);
    let agent0 = zeron_proto::RegistryAgent::new("fake-agent").unwrap();
    assert_eq!(zeron_harness::acp_registry::record(agent0).unwrap().version, "2.0.0");
    let statuses = client.call(methods::CHECK_HARNESS_UPDATES, json!({ "harness": "acp.fake-agent" })).await.unwrap();
    let status = find(&statuses, "harness", "acp.fake-agent").unwrap();
    assert_eq!(status["installedVersion"], "2.0.0", "{status}");
    assert_eq!(status["latestVersion"], "2.1.0");
    assert_eq!(status["phase"], "available");
    assert_eq!(status["canApply"], false);
    assert!(!dir.path().join("agents/fake-agent/2.1.0").exists());

    assert!(client
        .call(methods::SET_ACP_AGENT_ENV, json!({ "id": "fake-agent", "env": "not a pair" }))
        .await
        .is_err());
    let set = client
        .call(methods::SET_ACP_AGENT_ENV, json!({ "id": "fake-agent", "env": "FAKE_KEY=sk-1\n# note\nexport MODEL=\"m 1\"\n" }))
        .await
        .unwrap();
    assert_eq!(set["env"], "FAKE_KEY=sk-1\nMODEL=m 1\n");
    let got = client.call(methods::GET_ACP_AGENT_ENV, json!({ "id": "fake-agent" })).await.unwrap();
    assert_eq!(got["env"], set["env"]);
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("agents/fake-agent/env")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let agent = zeron_proto::RegistryAgent::new("fake-agent").unwrap();
    let (_, _, env) = zeron_harness::acp_registry::launch(agent).unwrap();
    assert!(env.contains(&("FAKE_KEY".to_owned(), "sk-1".to_owned())), "{env:?}");

    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../harness/tests/fixtures/fake-acp.sh");
    let own = client
        .call(
            methods::ADD_OWN_AGENT,
            json!({ "name": "Halcyon agent", "command": format!("'{}' --acp", fixture.display()), "env": "HALCYON=1" }),
        )
        .await
        .unwrap();
    assert_eq!(own["agent"]["own"], true, "{own}");
    assert!(own["agent"].get("delisted").is_none());
    assert!(find(&own["harnesses"], "id", "acp.own.halcyon-agent").is_some(), "{own}");
    let own_models = client
        .call(methods::LIST_MODELS, json!({ "harness": "acp.own.halcyon-agent" }))
        .await
        .expect("its models");
    assert!(own_models.to_string().contains("grok-4.5"), "{own_models}");
    assert!(client
        .call(methods::ADD_OWN_AGENT, json!({ "name": "Halcyon agent", "command": "true" }))
        .await
        .is_err(), "the same name twice");
    assert!(client
        .call(methods::ADD_OWN_AGENT, json!({ "name": "Nowhere", "command": "/no/such/agent" }))
        .await
        .is_err());
    client.call(methods::REMOVE_ACP_AGENT, json!({ "id": "own.halcyon-agent" })).await.unwrap();

    let removed = client.call(methods::REMOVE_ACP_AGENT, json!({ "id": "fake-agent" })).await.unwrap();
    let statuses = client.call(methods::CHECK_HARNESS_UPDATES, json!({})).await.unwrap();
    assert!(find(&statuses, "harness", "acp.fake-agent").is_none(), "untracked once removed");
    assert!(find(&removed["harnesses"], "id", "acp.fake-agent").is_none());
    let listed = client.call(methods::LIST_ACP_REGISTRY, json!({})).await.unwrap();
    assert!(find(&listed["agents"], "id", "fake-agent").unwrap().get("added").is_none());
    assert!(!dir.path().join("agents/fake-agent").exists());
}
