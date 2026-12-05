use std::path::PathBuf;
use std::process::Command;

fn zeron(dir: &std::path::Path) -> PathBuf {
    let link = dir.join("piton");
    #[cfg(unix)]
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_piton"), &link).unwrap();
    #[cfg(not(unix))]
    std::fs::copy(env!("CARGO_BIN_EXE_piton"), &link).unwrap();
    link
}

#[cfg(unix)]
#[test]
fn every_subcommand_s_help_is_the_shared_command_line_s() {
    let dir = tempfile::tempdir().unwrap();
    let zeron = zeron(dir.path());
    let version = env!("CARGO_PKG_VERSION");
    for path in zeron_cli::subcommand_paths(version) {
        let out = Command::new(&zeron)
            .args(&path)
            .arg("--help")
            .env("PITON_DATA_DIR", dir.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "{path:?}: {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_end(),
            zeron_cli::help_for(version, &path).trim_end(),
            "piton {} --help",
            path.join(" ")
        );
    }
}

#[test]
fn version_is_zeron_and_the_workspace_s() {
    let out = Command::new(env!("CARGO_BIN_EXE_piton"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("piton {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn a_bad_argument_exits_as_clap_does() {
    let out = Command::new(env!("CARGO_BIN_EXE_piton"))
        .arg("--no-such-flag")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--no-such-flag"));
}

#[test]
fn unsafe_data_and_ports_are_refused_before_engine_or_mcp_fast_paths() {
    let home = tempfile::tempdir().unwrap();
    let upstream = home.path().join(".zeron");
    std::fs::create_dir_all(&upstream).unwrap();
    std::fs::write(upstream.join("ipc-token"), "upstream-sentinel").unwrap();
    for binary in [env!("CARGO_BIN_EXE_piton"), env!("CARGO_BIN_EXE_piton-engine")] {
        for args in [vec!["status"], vec!["engine"], vec!["tool", "list"], vec!["mcp", "list"]] {
            let output = Command::new(binary)
                .args(&args)
                .env("HOME", home.path())
                .env("PITON_DATA_DIR", &upstream)
                .env_remove("PITON_IPC_PORT")
                .output().unwrap();
            assert!(!output.status.success(), "accepted old data: {binary} {args:?}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("refuses to use a Zeron data directory"));
        }
        for variable in ["PITON_IPC_TOKEN_FILE", "PITON_MCP_TOKEN_FILE", "PITON_RUN_FILE"] {
            let output = Command::new(binary)
                .args(["tool", "list"])
                .env("HOME", home.path())
                .env("PITON_DATA_DIR", home.path().join("fresh-piton"))
                .env(variable, upstream.join("ipc-token"))
                .env_remove("PITON_IPC_PORT")
                .output().unwrap();
            assert!(!output.status.success(), "accepted old token/run file through {variable}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("refuses to use a Zeron data directory"));
        }
        for port in [27654, 27655, 27871] {
            let output = Command::new(binary)
                .args(["tool", "list"])
                .env("HOME", home.path())
                .env("PITON_DATA_DIR", home.path().join("fresh-piton"))
                .env("PITON_IPC_PORT", port.to_string())
                .output().unwrap();
            assert!(!output.status.success(), "accepted old IPC port: {port}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("IPC port reserved for Zeron"));
        }
    }
    assert_eq!(std::fs::read_to_string(upstream.join("ipc-token")).unwrap(), "upstream-sentinel");
    assert_eq!(std::fs::read_dir(upstream).unwrap().count(), 1);
    assert!(!home.path().join("fresh-piton").exists());
}
