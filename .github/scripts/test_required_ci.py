"""Contract between the independent jobs and branch protection."""

import json
from pathlib import Path
import subprocess
import sys
import unittest


JOBS = "rust security integration formatting clippy actionlint release javascript pr-gate".split()


class RequiredCI(unittest.TestCase):
    def run_check(self, jobs, expected):
        result = subprocess.run(
            [sys.executable, Path(__file__).with_name("required_ci.py")],
            input=json.dumps(jobs), capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
        self.assertIn("Apple Silicon", result.stdout)
        return result.stdout

    def test_only_success_for_every_required_job_passes(self):
        for state in ("success", "failure", "cancelled", "skipped", "pending", "queued", "neutral", None):
            with self.subTest(state=state):
                jobs = {name: {"result": "success"} for name in JOBS if name != "security"}
                if state:
                    jobs["security"] = {"result": state}
                report = self.run_check(jobs, 0 if state == "success" else 1)
                self.assertIn(f"| security | {state or 'missing'} |", report)

    def test_another_success_cannot_replace_a_required_job(self):
        jobs = {name: {"result": "success"} for name in JOBS if name != "clippy"}
        jobs["audit"] = {"result": "success"}
        self.assertIn("| clippy | missing |", self.run_check(jobs, 1))
