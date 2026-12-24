"""Contract between the seven independent jobs and branch protection."""

import json
from pathlib import Path
import subprocess
import sys
import unittest


class RequiredCI(unittest.TestCase):
    def test_only_seven_successes_pass(self):
        for state in ("success", "failure", "cancelled", "skipped", "pending", None):
            with self.subTest(state=state):
                jobs = {str(i): {"result": "success"} for i in range(6)}
                if state:
                    jobs["security"] = {"result": state}
                result = subprocess.run(
                    [sys.executable, Path(__file__).with_name("required_ci.py")],
                    input=json.dumps(jobs), capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, 0 if state == "success" else 1, result.stderr)
                if state:
                    self.assertIn(f"| security | {state} |", result.stdout)
