//! Isolated integration-test helper. Credentials are accepted only on stdin.
use serde::Deserialize;
use std::{io::Read, path::PathBuf};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    operation: String,
    data_dir: PathBuf,
    endpoint: Option<String>,
    key: Option<String>,
}
fn main() {
    if let Err(error) = run() {
        eprintln!("Piton link probe: {error}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    std::io::stdin().take(32 * 1024).read_to_end(&mut bytes)?;
    // Do not echo serde errors: they can include input fragments.
    let input: Input = serde_json::from_slice(&bytes).map_err(|_| "Invalid probe input")?;
    let result = match input.operation.as_str() {
        "connect" => {
            let endpoint = input.endpoint.as_deref().ok_or("Missing endpoint")?;
            let key = input.key.as_deref().ok_or("Missing key")?;
            let config = piton_link::verify_blocking(endpoint, key)?;
            config.save(&input.data_dir, key)?;
            serde_json::json!({"profileId":config.profile_id(),"config":config})
        }
        "disconnect" => {
            piton_link::disconnect(&input.data_dir)?;
            serde_json::json!({"disconnected":true})
        }
        "status" => {
            let config = piton_link::LinkConfig::load(&input.data_dir)?;
            serde_json::json!({"profileId":config.as_ref().map(|c|c.profile_id()),"config":config})
        }
        _ => return Err("Unknown probe operation".into()),
    };
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}
