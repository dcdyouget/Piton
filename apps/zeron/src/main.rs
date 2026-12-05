use zeron_cli::{Engines, Launch};

fn main() -> anyhow::Result<()> {
    zeron_cli::validate_environment()?;
    if std::env::args().nth(1).as_deref() == Some("mcp-proxy") {
        return zeron_mcp::proxy::run();
    }
    if let Some(result) = zeron_mcp::cli::try_fast_path() {
        return result;
    }
    match zeron_cli::run(zeron_update::current_version(), Engines::InProcess) {
        Launch::Done(result) => result,
        Launch::Engine(command) => zeron_app::run_engine_command(command),
        #[cfg(target_os = "linux")]
        Launch::Appshot => anyhow::bail!("Appshots are the desktop app's: open Piton and use its shortcut"),
        Launch::Window { .. } => anyhow::bail!(
            "this `piton` has no window: open the Piton app, or run `piton headless` for the engine alone"
        ),
    }
}
