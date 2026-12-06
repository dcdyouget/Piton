#!/usr/bin/env python3
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import rig


class RigIsolation(unittest.TestCase):
    def test_every_provider_is_pinned_inside_the_run(self):
        root = Path("/run")
        env = rig.engine_env(root / "home", root / "data", 1234,
                             root / "home/grok", root)
        self.assertEqual(env["GROK_EXECUTABLE"], "/run/home/grok")
        for harness, var in rig.PINS.items():
            if harness != "grok":
                self.assertTrue(env[var].startswith("/run/not-installed/"), var)
        self.assertEqual(env["PITON_DATA_DIR"], "/run/data")
        self.assertEqual(env["PITON_IPC_PORT"], "1234")
        self.assertEqual(env["TMPDIR"], "/run/tmp")
        self.assertEqual(env["PITON_NO_LOGIN_SHELL"], "1")
        self.assertFalse(any(key.startswith("ZERON_") for key in env))

    def test_launcher_reports_versions_and_records_forbidden_commands(self):
        with tempfile.TemporaryDirectory(prefix="rig 'quoted' ") as directory:
            launcher = Path(directory) / "grok"
            rig.write_launcher(launcher, "1.0.0")
            original = launcher.read_bytes()
            for args, expected in ((["version"], "grok 1.0.0"),
                                   (["update", "--check"], "Latest Grok release: 1.1.0")):
                result = subprocess.run([launcher, *args], capture_output=True, text=True)
                self.assertEqual(result.returncode, 0)
                self.assertEqual(result.stdout.strip(), expected)
                self.assertEqual(launcher.read_bytes(), original)
            marker = launcher.parent / "unexpected-command"
            self.assertFalse(marker.exists())
            result = subprocess.run([launcher, "update"], capture_output=True)
            self.assertEqual(result.returncode, 2)
            self.assertEqual(marker.read_text(), "update\n")

    def test_scenario_only_uses_detection_and_check_rpcs(self):
        with tempfile.TemporaryDirectory() as directory:
            def fake_call(executable, port, data, method, params):
                if method == "ListHarnesses":
                    return [{"id": "grok", "installed": True, "canInstall": False}]
                return None
            with patch.object(rig, "call", side_effect=fake_call) as call, \
                 patch.object(rig, "client", return_value="status"), \
                 patch.object(rig, "checked_status") as check:
                # A real disposable process exercises cleanup without an engine.
                root = rig.scenario(Path("/usr/bin/true"), Path("/unused"), directory,
                                    "external_update")
            self.assertEqual(check.call_count, 2)
            self.assertEqual(check.call_args.args[-2:], ("1.1.0", "current"))
            self.assertLessEqual({c.args[3] for c in call.call_args_list},
                                 {"SetHarnessEnabled", "ListHarnesses", "StopEngine"})
            self.assertIn("grok 1.1.0", (root / "home/grok").read_text())


if __name__ == "__main__":
    unittest.main()
