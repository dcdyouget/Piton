#!/usr/bin/env python3
"""Exercise provider detection and update checks without installing a provider."""
import argparse
import json
import os
from pathlib import Path
import shlex
import signal
import socket
import subprocess
import tempfile

GUI_PATH = "/usr/bin:/bin:/usr/sbin:/sbin"
RESERVED_PORTS = {27654, 27655, 27871, 28654, 28871}
PINS = {
    "claude-code": "CLAUDE_CODE_EXECUTABLE", "codex": "CODEX_EXECUTABLE",
    "cursor": "CURSOR_SDK_SHIM_EXECUTABLE", "devin": "DEVIN_EXECUTABLE",
    "grok": "GROK_EXECUTABLE", "hermes": "HERMES_EXECUTABLE", "pi": "PI_EXECUTABLE",
    "opencode": "OPENCODE_EXECUTABLE", "antigravity": "ANTIGRAVITY_ACP_EXECUTABLE",
    "muse": "MUSE_EXECUTABLE", "fx": "FX_EXECUTABLE",
}
SCENARIOS = ("available", "current", "external_update", "missing")


def free_port():
    while True:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        if port not in RESERVED_PORTS:
            return port


def engine_env(home, data, port, launcher, root):
    return {
        "HOME": str(home), "PATH": GUI_PATH, "TMPDIR": str(root / "tmp"),
        "PITON_DATA_DIR": str(data), "PITON_IPC_PORT": str(port),
        "PITON_NO_LOGIN_SHELL": "1", "PITON_EDGE_URL": "http://127.0.0.1:1",
        "PITON_DISABLE_NOTIFICATIONS": "1",
        "XDG_CONFIG_HOME": str(home / ".config"),
        "XDG_DATA_HOME": str(home / ".local/share"),
        "XDG_CACHE_HOME": str(home / ".cache"), "RUST_LOG": "warn",
        **{var: str(root / "not-installed" / h) for h, var in PINS.items()},
        "GROK_EXECUTABLE": str(launcher),
    }


def write_launcher(launcher, version):
    """Only version and update --check are allowed; other calls leave evidence."""
    marker = shlex.quote(str(launcher.parent / "unexpected-command"))
    launcher.write_text(f'''#!/bin/sh
case "$*" in
  version|--version) echo 'grok {version}' ;;
  'update --check') echo 'Latest Grok release: 1.1.0' ;;
  *) printf '%s\\n' "$*" >> {marker}; exit 2 ;;
esac
''')
    launcher.chmod(0o755)


def client(executable, port, data, *args):
    result = subprocess.run(
        [str(executable), args[0], str(port), str(data), *args[1:]],
        capture_output=True, text=True, timeout=90, check=True,
    )
    return result.stdout.strip()


def call(executable, port, data, method, params):
    value = json.loads(client(executable, port, data, "call", method, json.dumps(params)))
    if isinstance(value, dict) and "error" in value:
        raise AssertionError(f"{method}: {value['error']}")
    return value


def checked_status(executable, port, data, expected_version, expected_phase):
    rows = call(executable, port, data, "CheckHarnessUpdates", {"harness": "grok"})
    row = next(row for row in rows if row["harness"] == "grok")
    assert row["canApply"] is False, row
    assert row.get("installedVersion") == expected_version, row
    assert row["latestVersion"] == "1.1.0", row
    assert row["phase"] == expected_phase, row
    assert not row.get("error"), row
    print("CHECK:", json.dumps(row), flush=True)
    return row


def scenario(engine, executable, parent, name):
    root = Path(tempfile.mkdtemp(prefix=f"{name}-", dir=parent))
    home, data = root / "home", root / "data"
    for directory in (home, data, root / "tmp"):
        directory.mkdir()
    launcher = home / "grok"
    version = "1.1.0" if name == "current" else "1.0.0"
    if name != "missing":
        write_launcher(launcher, version)
    port = free_port()
    env = engine_env(home, data, port, launcher, root)
    print(f"{name}: port={port} artifacts={root}", flush=True)
    with (root / "engine.log").open("w") as log:
        proc = subprocess.Popen([str(engine)], env=env, cwd=root, stdout=log,
                                stderr=log, start_new_session=True)
        try:
            for harness in PINS:
                call(executable, port, data, "SetHarnessEnabled",
                     {"harness": harness, "enabled": harness == "grok" and name != "missing"})
            rows = call(executable, port, data, "ListHarnesses", {})
            descriptor = next(row for row in rows if row["id"] == "grok")
            assert descriptor["installed"] is (name != "missing"), descriptor
            assert not descriptor.get("canInstall", False), descriptor
            print("DETECTION:", json.dumps(descriptor), flush=True)
            if name != "missing":
                original = launcher.read_bytes()
                checked_status(executable, port, data, version,
                               "current" if name == "current" else "available")
                assert launcher.read_bytes() == original, "check modified the provider"
                if name == "external_update":
                    # Simulate a change made outside Piton. Replace the inode so
                    # the normal executable fingerprint cache must notice it.
                    replacement = home / "grok-new"
                    write_launcher(replacement, "1.1.0")
                    original = replacement.read_bytes()
                    replacement.replace(launcher)
                    checked_status(executable, port, data, "1.1.0", "current")
                print(client(executable, port, data, "watch", "WatchHarnessUpdates",
                             "{}", "1", "grok"), flush=True)
                assert not (home / "unexpected-command").exists(), "non-check command ran"
                assert launcher.read_bytes() == original, "watch modified provider"
            else:
                assert not launcher.exists(), "detection installed a provider"
            print(f"PASS {name}", flush=True)
        finally:
            try:
                if proc.poll() is None:
                    call(executable, port, data, "StopEngine", {})
                    proc.wait(timeout=20)
            finally:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.wait()
    return root


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("engine", type=Path)
    parser.add_argument("scenarios", nargs="*", metavar="SCENARIO",
                        help=", ".join(SCENARIOS) + " (default: all)")
    parser.add_argument("--client", type=Path, default=os.environ.get("RIGCLIENT",
        "scripts/provider-update-rig/rigclient/target/debug/rigclient"))
    parser.add_argument("--dir", type=Path, default=os.environ.get("RIG_DIR"))
    args = parser.parse_args()
    if any(name not in SCENARIOS for name in args.scenarios):
        parser.error("scenarios must be chosen from " + ", ".join(SCENARIOS))
    for executable in (args.engine, args.client):
        if not executable.is_file() or not os.access(executable, os.X_OK):
            parser.error(f"not an executable: {executable}")
    parent = args.dir.resolve() if args.dir else Path(tempfile.mkdtemp(prefix="piton-provider-checks-"))
    parent.mkdir(parents=True, exist_ok=True)
    for name in args.scenarios or SCENARIOS:
        scenario(args.engine.resolve(), args.client.resolve(), parent, name)


if __name__ == "__main__":
    main()
