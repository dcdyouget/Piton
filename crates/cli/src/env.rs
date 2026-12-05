pub const DEFAULT_EDGE_URL: &str = "http://127.0.0.1:1";

pub const DEFAULT_WORKOS_CLIENT_ID: &str = "";

pub fn edge_url_from_env() -> String {
    std::env::var("PITON_EDGE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_EDGE_URL.into())
}

// Piton has no WorkOS account flow. A link supplies its own authentication.
pub fn workos_client_id_from_env(_edge_token: &Option<String>) -> Option<String> {
    None
}

pub fn ipc_port_from_env() -> u16 {
    ipc_port_from(std::env::var("PITON_IPC_PORT").ok().as_deref())
}

pub fn ipc_port_from(value: Option<&str>) -> u16 {
    try_ipc_port_from(value).expect("unsafe Piton IPC port")
}

pub fn try_ipc_port_from(value: Option<&str>) -> std::io::Result<u16> {
    let port = value.and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_IPC_PORT);
    zeron_launch::validate_ipc_port(port)?;
    Ok(port)
}

pub const DEFAULT_IPC_PORT: u16 = if cfg!(debug_assertions) { 28871 } else { 28654 };

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_isolated_and_workos_is_disabled() {
        assert_eq!(DEFAULT_IPC_PORT, if cfg!(debug_assertions) { 28871 } else { 28654 });
        assert_ne!(DEFAULT_IPC_PORT, 27654);
        assert_ne!(DEFAULT_IPC_PORT, 27871);
        assert_eq!(ipc_port_from(Some("invalid")), DEFAULT_IPC_PORT);
        assert_eq!(ipc_port_from(Some("30001")), 30001);
        for port in ["27654", "27655", "27871"] {
            assert!(try_ipc_port_from(Some(port)).is_err());
        }
        assert_eq!(workos_client_id_from_env(&None), None);
        assert_eq!(workos_client_id_from_env(&Some("link-token".into())), None);
        assert!(!DEFAULT_EDGE_URL.contains("zeron.sh"));
    }
}
