use std::sync::Arc;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_proto::HarnessId;
use zeron_rpc::{RpcError, RpcService, methods};

#[tokio::test]
async fn piton_refuses_removed_features_before_forwarding_and_keeps_local_services() {
    let temp = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        &temp.path().join("engine"),
        Arc::new(HarnessRegistry::new()),
        HarnessId::Mock,
        None,
    )
    .unwrap();
    let rpc = core.rpc_service();
    for (method, params) in [
        (
            methods::WATCH_PREVIEWS,
            serde_json::json!({"chatId":"chat", "targetDeviceId":"peer"}),
        ),
        (methods::CLOUD_ENABLE, serde_json::json!({})),
        (methods::VAULT_STATUS, serde_json::json!({})),
        (methods::BILLING_CHECKOUT, serde_json::json!({})),
        (
            methods::LIST_AGENT_ACCOUNTS,
            serde_json::json!({"targetDeviceId":"cloud-account"}),
        ),
    ] {
        assert!(
            matches!(
                rpc.handle(method, params).await,
                Err(RpcError::Failed(message)) if message.contains("unavailable in Piton")
            ),
            "{method} must fail before routing or accessing commercial services"
        );
    }
    assert!(
        rpc.handle(methods::ENGINE_READY, serde_json::json!({}))
            .await
            .is_ok()
    );
    assert!(
        rpc.handle(methods::LIST_MCP_SERVERS, serde_json::json!({}))
            .await
            .is_ok()
    );
    assert!(
        rpc.handle(methods::LIST_AGENT_ACCOUNTS, serde_json::json!({}))
            .await
            .is_ok()
    );
    core.shutdown().await;
}
