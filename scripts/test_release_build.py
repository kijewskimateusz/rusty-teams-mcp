"""Use an independent repository so that no test touches the real checkout."""

from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import release_build as build
import release_notes


class SourceTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.enterContext(patch.object(release_notes, "ROOT", self.root))
        self.git("init", "-q", "--initial-branch=feature")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "fixture@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "tag.gpgsign", "false")
        self.git("config", "core.hooksPath", "/dev/null")
        self.first = self.commit("0.12.0")

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def commit(self, version):
        (self.root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{version}"\n')
        self.git("add", "Cargo.toml")
        self.git("commit", "-qm", version)
        return self.git("rev-parse", "HEAD")

    def test_tags_are_checked_against_the_selected_version(self):
        self.commit("1.0.0")
        self.assertFalse(build.select(self.git("rev-parse", "HEAD"), "v1.0.0").prerelease)
        self.assertTrue(build.select(self.first, "v0.12.0").prerelease)
        self.assertEqual(build.select(self.first, None).version, "0.12.0")
        for invalid in ("0.12.0", "v1.0.0", "v0.12.0-rc.1", "nightly-fake"):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                build.select(self.first, invalid)
        self.commit("2.0.0-rc.1")
        self.assertTrue(build.select(self.git("rev-parse", "HEAD"), "v2.0.0-rc.1").prerelease)

    def test_nightly_uses_commit_date_and_keeps_cargo_version(self):
        nightly = build.select(self.first, "nightly")
        self.assertTrue(nightly.prerelease)
        self.assertEqual(nightly.version, "0.12.0")
        day = self.git("show", "-s", "--format=%cs", self.first).replace("-", "")
        self.assertEqual(nightly.tag, f"nightly-{day}-{self.first[:7]}")
        self.assertEqual(nightly, build.select(self.first, "nightly"))
