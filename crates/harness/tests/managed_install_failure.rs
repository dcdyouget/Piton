#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zeron_harness::{AcpHarness, Harness, HarnessError, RunControls};
use zeron_proto::{RunRequest, SandboxLevel};

#[tokio::test]
async fn missing_provider_never_invokes_npm() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let npm = bin.join("npm");
    std::fs::write(
        &npm,
        format!(
            "#!/bin/sh\n: > '{}'\nexit 254\n",
            dir.path().join("npm-ran").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).unwrap();

    unsafe {
        std::env::set_var("PITON_ADAPTERS_DIR", dir.path().join("adapters"));
        std::env::set_var("PITON_NO_LOGIN_SHELL", "1");
        std::env::set_var("PATH", &bin);
        std::env::set_var("HOME", dir.path());
        std::env::remove_var("GROK_EXECUTABLE");
    }

    let harness = AcpHarness::grok();
    let (_steer_tx, steering) = mpsc::channel(1);
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| tokio::sync::oneshot::channel().1),
        steering,
        interrupt: CancellationToken::new(),
        turn: Default::default(),
    };
    let request = RunRequest {
        mcp: None,
        prompt: "hi".into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: "/tmp".into(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    };

    let err = match harness.run(request, controls).await {
        Err(e) => e,
        Ok(_) => panic!("run() must fail when the provider is missing"),
    };
    assert!(matches!(err, HarnessError::NotInstalled(_)), "{err}");
    assert!(
        !dir.path().join("npm-ran").exists(),
        "provider discovery must not invoke npm"
    );
    assert!(
        !dir.path().join("adapters").exists(),
        "provider discovery must not create an install"
    );
}
