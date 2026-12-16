from importlib import import_module
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from prepare_release import Candidate
import release_checks as checks

packager = import_module("package-teams-mcp")


class VersionTests(unittest.TestCase):
    def test_strict_release_versions(self):
        for version in ("0.1.0", "10.11.99-rc.2"):
            with self.subTest(version=version), patch.object(checks, "VERSION", version):
                checks.check_version(version)
        for version in ("v1.2.3", "1.2", "1.2.3-rc", "1.2.3-rc.1.2", "1.2.3\n", "1.2.3+sha",
                        "1.2.3-beta.1", "01.2.3", "1.2.3-rc.01", "1.2.3;exit 0", "1.٢.3", ""):
            with self.subTest(version=version), patch.object(checks, "VERSION", version):
                with self.assertRaises(ValueError):
                    checks.check_version(version)

    def test_workspace_package_and_binary_must_agree(self):
        wrong = "1" + checks.VERSION
        with self.assertRaisesRegex(ValueError, "workspace version"):
            checks.check_version(wrong)
        metadata = {"packages": [{"name": "teams-mcp", "version": wrong}]}
        with patch("subprocess.check_output", return_value=json.dumps(metadata)) as command:
            with self.assertRaisesRegex(ValueError, "package version"):
                checks.check_cargo(checks.VERSION)
            self.assertIn("--locked", command.call_args.args[0])
        with patch("subprocess.check_output", return_value=f"teams-mcp {wrong}\n"):
            with self.assertRaisesRegex(RuntimeError, "--version"):
                packager.check_cli("teams-mcp")
        messages = [{"id": 1, "result": {"serverInfo": {"name": "teams-mcp", "version": wrong}}},
                    {"id": 2, "result": {"tools": []}}]
        with patch("subprocess.run") as run:
            run.return_value.stdout = "\n".join(map(json.dumps, messages))
            with self.assertRaisesRegex(RuntimeError, "identity"):
                packager.smoke(Path("/synthetic/teams-mcp"), Path("/synthetic"), [], set())

    def test_only_manual_protected_main_at_the_selected_sha(self):
        env = dict(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_REF="refs/heads/main",
                   GITHUB_REF_PROTECTED="true", RELEASE_VERSION=checks.VERSION,
                   GITHUB_SHA="a" * 40, DRY_RUN="true")
        with patch("prepare_release.git", return_value=env["GITHUB_SHA"]):
            self.assertTrue(Candidate.from_actions(env).dry_run)
            for key, value in (("GITHUB_EVENT_NAME", "push"), ("GITHUB_EVENT_NAME", "pull_request"),
                               ("GITHUB_REF", "refs/tags/v1.0.0"), ("GITHUB_REF", "refs/heads/feature"),
                               ("GITHUB_REF_PROTECTED", "false"), ("GITHUB_SHA", "b" * 40),
                               ("DRY_RUN", ""), ("DRY_RUN", "no")):
                with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                    Candidate.from_actions({**env, key: value})


class AssetTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.archive = self.root / checks.archive_name(checks.VERSION)
        self.archive.write_bytes(b"synthetic release")
        self.digest = checks.sha256(self.archive)
        self.checksum = self.archive.with_suffix(".gz.sha256")
        self.write_checksum()

    def write_checksum(self):
        self.checksum.write_text(f"{checks.sha256(self.archive)}  {self.archive.name}\n")

    def verify(self):
        return checks.verify_assets(self.root, checks.VERSION, self.digest)

    def test_only_the_two_tested_files(self):
        first, second = self.verify()
        self.assertEqual((first.digest, second.digest), (self.digest, checks.sha256(self.checksum)))
        self.assertEqual(first.size, self.archive.stat().st_size)
        extra = self.root / ".hidden"
        extra.mkdir()
        with self.assertRaises(ValueError):
            self.verify()
        extra.rmdir()
        self.checksum.unlink()
        with self.assertRaises(ValueError):
            self.verify()
        self.checksum.symlink_to(self.archive)
        with self.assertRaises(ValueError):
            self.verify()

    def test_wrong_version_in_filename(self):
        self.archive.rename(self.root / checks.archive_name("1" + checks.VERSION))
        with self.assertRaises(ValueError):
            self.verify()

    def test_rejects_modified_archive_even_with_rewritten_checksum(self):
        self.archive.write_bytes(b"different package")
        self.write_checksum()
        with self.assertRaisesRegex(ValueError, "build job"):
            self.verify()

    def test_rejects_empty_or_injected_checksum_and_empty_archive(self):
        for malformed in ("", "wrong", self.checksum.read_text() * 2, f"{self.digest}  wrong.tar.gz\n"):
            self.checksum.write_text(malformed)
            with self.assertRaises(ValueError):
                self.verify()
        self.archive.write_bytes(b"")
        self.digest = checks.sha256(self.archive)
        self.write_checksum()
        with self.assertRaises(ValueError):
            self.verify()

    def test_runner_timestamps_and_permissions_do_not_change_the_archive(self):
        stage = self.root / "teams-mcp"
        stage.mkdir()
        for name in ("teams-mcp", "README.md", "LICENSE", packager.MENU, packager.HELPER,
                     packager.APP / "Contents/Info.plist", packager.APP / "Contents/_CodeSignature/CodeResources"):
            file = stage / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(b"fixture")
        original = packager.create_archive(self.root, stage, "1.2.3").read_bytes()
        for path in stage.rglob("*"):
            if not path.is_file():
                continue
            os.utime(path, times=(123456, 123456))
            path.chmod(0o644)
        self.assertEqual(original, packager.create_archive(self.root, stage, "1.2.3").read_bytes())


if __name__ == "__main__":
    unittest.main()
