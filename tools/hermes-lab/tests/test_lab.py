"""The lab's own decisions. None of these tests starts Hermes or reaches the network."""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import lab


class Tags(unittest.TestCase):
    def test_only_stable_supported_tags_are_taken(self):
        self.assertEqual(lab.parse_tag("v1.1.1"), (1, 1, 1))
        for tag in ("v2026.9.24", "v1.2.0-rc.1", "main", "v0.22.4", "1.1.1"):
            with self.subTest(tag), self.assertRaises(lab.LabError):
                lab.parse_tag(tag)

    def test_the_newest_is_chosen_by_version_among_stable_tags(self):
        listing = "".join("0\trefs/tags/{}\n".format(name) for name in (
            "v1.0.10", "v1.0.10^{}", "v1.0.9", "v2026.9.24", "v1.1.0-rc.2", "waived-rc.2-v1.0.2-1"))
        self.assertEqual(lab.newest_tag(listing), "v1.0.10")
        with self.assertRaises(lab.LabError):
            lab.newest_tag("0\trefs/tags/v2026.9.24\n")


class Gates(unittest.TestCase):
    def setUp(self):
        self.gates = lab.read_gates(lab.GATES.read_text(encoding="utf-8"))

    def test_the_default_checks_come_from_the_release_gates(self):
        live = self.gates["live-tests"]
        command = lab.lab_command(live)
        self.assertEqual(command.replace(" --no-fail-fast", ""), live.command)
        self.assertEqual(command.count("cargo test --no-fail-fast "), 1)
        smoke = lab.lab_command(self.gates["smoke-phase1"])
        self.assertIn("TALARIA_SMOKE_TERMINAL=herdr ", smoke)
        self.assertIn("--suite phase1", smoke)

    def test_what_a_script_cannot_stand_in_for_is_refused(self):
        for name in lab.NEEDS_REAL_MODEL + ("live-remote", "live-exact", "fmt"):
            with self.subTest(name), self.assertRaises(lab.LabError):
                lab.lab_command(self.gates[name])


class Homes(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(folder.cleanup)
        self.base = Path(folder.name)
        self.lab = lab.Lab(self.base, "v1.1.1")

    def test_no_key_and_no_other_home_reaches_the_gateway_or_a_check(self):
        caller = {"PATH": "/usr/bin", "HOME": "/somewhere", "HERMES_HOME": "/real/.hermes",
                  "OPENROUTER_API_KEY": "k", "GITHUB_TOKEN": "t", "OLLAMA_API_KEY": "k"}
        with mock.patch.dict(os.environ, caller, clear=True):
            for env in (self.lab.gateway_env(), self.lab.check_env()):
                self.assertEqual(env["HERMES_HOME"], str(self.lab.hermes_home))
                self.assertEqual(env["HOME"], str(self.lab.home))
                self.assertFalse([name for name in env if name.endswith(("_KEY", "_TOKEN"))])

    def test_a_folder_too_long_for_a_socket_is_refused(self):
        with self.assertRaisesRegex(lab.LabError, "shorter --dir"):
            lab.Lab(self.base / ("x" * 90), "v1.1.1")

    def test_a_changed_hermes_is_refused(self):
        source = self.lab.source
        source.mkdir(parents=True)
        git = ["git", "-C", str(source), "-c", "user.name=t", "-c", "user.email=t@example.com",
               "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
        subprocess.run(git + ["init", "-q"], check=True)
        (source / "a").write_text("a")
        subprocess.run(git + ["add", "a"], check=True)
        subprocess.run(git + ["commit", "-qm", "a"], check=True)
        subprocess.run(git + ["tag", "v1.1.1"], check=True)
        self.lab.require_stock()
        (source / "a").write_text("b")
        with self.assertRaisesRegex(lab.LabError, "not an unchanged Hermes"):
            self.lab.require_stock()

    def spawn(self):
        for folder in (self.lab.home, self.lab.logs):
            folder.mkdir(parents=True, exist_ok=True)
        code = "import time; print('up', flush=True); time.sleep(600)"
        child = self.lab.spawn("model", [sys.executable, "-c", code], dict(os.environ))
        self.addCleanup(child.wait)
        self.addCleanup(child.kill)
        log = self.lab.logs / "model.log"
        self.lab.wait_for("model", child, lambda: log.read_text())
        return child

    def test_stop_ends_what_the_lab_started(self):
        child = self.spawn()
        self.assertEqual(self.lab.stop(), ["model"])
        self.assertIsNotNone(child.wait(timeout=10))
        self.assertEqual(self.lab.stop(), [])

    def test_a_reused_process_id_is_left_alone(self):
        child = self.spawn()
        rows = json.loads(self.lab.state.read_text())
        rows["model"]["started"] = "Thu Jan  1 00:00:00 1970"
        self.lab.state.write_text(json.dumps(rows))
        self.assertEqual(self.lab.stop(), [])
        self.assertIsNone(child.poll())

    def test_a_start_that_fails_shows_the_log(self):
        for folder in (self.lab.home, self.lab.logs):
            folder.mkdir(parents=True, exist_ok=True)
        child = self.lab.spawn("gateway", [sys.executable, "-c", "print('port in use')"], dict(os.environ))
        with self.assertRaisesRegex(lab.LabError, "port in use"):
            self.lab.wait_for("gateway", child, lambda: None)


if __name__ == "__main__":
    unittest.main()
