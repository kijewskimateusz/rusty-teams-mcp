"""Public audit output must distinguish incomplete scans without exposing advisories."""

import json
import subprocess
import unittest
from unittest.mock import patch

from dependency_audit import report


def scan(count=0, warnings=0):
    data = {
        "database": {"advisory-count": 5},
        "lockfile": {"dependency-count": 2},
        "vulnerabilities": {"count": count, "found": count > 0, "list": ["private"] * count},
        "warnings": {"unmaintained": ["private"] * warnings},
    }
    return subprocess.CompletedProcess([], int(count > 0), json.dumps(data), "")


class AuditTests(unittest.TestCase):
    def test_only_a_complete_empty_report_is_clean(self):
        for result, expected in ((scan(), "No findings"), (scan(2, 1), "Vulnerabilities 2, warnings 1"),
                                 (scan(0, 3), "Vulnerabilities 0, warnings 3")):
            with patch("subprocess.run", return_value=result):
                message = report("cargo-audit")
                self.assertIn(expected, message)
                self.assertNotIn("private", message)

    def test_incomplete_audits_never_report_success_or_private_details(self):
        failed = scan()
        failed.returncode = 1
        invalid = scan()
        invalid.stdout = '{"database":null}'
        unavailable = scan()
        unavailable.stderr = "error: private database details"
        for result in (failed, invalid, unavailable, OSError("private"), subprocess.TimeoutExpired([], 1)):
            with self.subTest(result=result), patch("subprocess.run", side_effect=[result]):
                message = report("cargo-audit")
                self.assertIn("incomplete", message)
                self.assertNotIn("private", message)
