#![cfg_attr(windows, windows_subsystem = "windows")]

use zeron_cli::{Engines, Launch};

fn main() -> anyhow::Result<()> {
    zeron_cli::validate_environment()?;
    if let Some(result) = zeron_mcp::cli::try_fast_path() {
        return result;
    }
    match std::env::args().nth(1).as_deref() {
        Some("--noop-browser") => Ok(()),
        Some("mcp-proxy") => zeron_mcp::proxy::run(),
        Some("--version" | "-V") => {
            println!("piton-engine {}", zeron_update::current_version());
            Ok(())
        }
        Some("--build-id") => {
            println!("{}", zeron_engine::build_id());
            Ok(())
        }
        None => zeron_app::background::run(),
        Some(_) => match zeron_cli::run(zeron_update::current_version(), Engines::InProcess) {
            Launch::Done(result) => result,
            Launch::Engine(command) => zeron_app::run_engine_command(command),
            Launch::Window { .. } => {
                anyhow::bail!("piton-engine has no window: open the Piton app")
            }
            #[cfg(target_os = "linux")]
            Launch::Appshot => anyhow::bail!("piton-engine has no window: open the Piton app"),
        },
    }
}
