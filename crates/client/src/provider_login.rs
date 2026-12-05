//! The former Cloud/Vault Provider login is unavailable in Piton.
//! Local Provider authentication continues through `providers` and AgentAccounts.
use crate::Client;
use crate::error::{ClientError, Result};
use std::time::Duration;
use tokio::io::AsyncReadExt as _;
use tokio::net::TcpStream;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginProvider {
    Claude,
    Codex,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderLoginStart {
    pub login_id: String,
    pub url: String,
}

fn unavailable() -> ClientError {
    ClientError::Unsupported(
        "Cloud Provider sharing is unavailable in Piton. Use this device's Provider login.".into(),
    )
}

impl Client {
    pub async fn provider_login_start(
        &self,
        _provider: LoginProvider,
        _done_url: &str,
    ) -> Result<ProviderLoginStart> {
        Err(unavailable())
    }
    pub async fn provider_login_finish(&self, _login_id: &str) -> Result<()> {
        Err(unavailable())
    }
    pub fn provider_login_cancel(&self, _login_id: &str) {}
}

pub(crate) async fn read_request_target(socket: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    let read = async {
        while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 16 * 1024 {
            let n = socket.read(&mut chunk).await.ok()?;
            if n == 0 {
                break;
            }
            head.extend_from_slice(&chunk[..n]);
        }
        Some(())
    };
    tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .ok()??;
    let line = String::from_utf8_lossy(&head);
    let mut parts = line.lines().next()?.split_whitespace();
    (parts.next()? == "GET").then_some(())?;
    parts
        .next()
        .filter(|target| target.starts_with('/'))
        .map(str::to_string)
}

pub(crate) fn http_response(status: &str, headers: &[(&str, &str)], body: &str) -> String {
    let mut response = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    response.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    ));
    response
}
