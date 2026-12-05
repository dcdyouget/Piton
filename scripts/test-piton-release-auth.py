#!/usr/bin/env python3
"""Verify a release engine rejects development bearer identity before opening a profile."""
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile

if len(sys.argv) != 2:
    raise SystemExit("Usage: test-piton-release-auth.py /path/to/release/piton-engine")
binary = Path(sys.argv[1]).resolve(strict=True)
workspace = Path(__file__).resolve().parent.parent
scratch = workspace / ".local"
scratch.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(prefix="release-auth-", dir=scratch) as directory:
    key = secrets.token_urlsafe(32) + "@must-not-be-a-profile"
    environment = {k: v for k, v in os.environ.items() if not k.startswith(("PITON_", "ZERON_"))}
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    environment.update(PITON_DATA_DIR=directory, PITON_IPC_PORT=str(port), PITON_EDGE_TOKEN=key)
    try:
        result = subprocess.run([str(binary), "headless"], env=environment,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=15)
    except subprocess.TimeoutExpired:
        raise SystemExit("FAIL: release engine did not reject development credentials promptly") from None
    output = result.stdout + result.stderr
    root = Path(directory)
    failures = []
    if result.returncode == 0:
        failures.append("unexpected successful startup")
    if b"Development bearer credentials are disabled" not in output:
        failures.append("expected safe refusal message missing")
    if key.encode() in output:
        failures.append("credential appeared in diagnostic output")
    if (root / "profiles").exists() or (root / "orgs").exists():
        failures.append("workspace profile was created before rejection")
    if any(key in str(path.relative_to(root)) for path in root.rglob("*")):
        failures.append("credential appeared in a path")
    if failures:
        raise SystemExit("FAIL: " + "; ".join(failures))
    print("PASS: release rejects development bearer without echoing it or opening a profile")
