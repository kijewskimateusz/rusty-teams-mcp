from importlib import import_module
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import release_checks as checks

packager = import_module("package-teams-mcp")


class VersionTests(unittest.TestCase):
    def test_strict_release_versions(self):
        for version in ("0.1.0", "10.11.99-rc.2"):
            with self.subTest(version=version):
                checks.check_version(version)
        for version in ("v1.2.3", "1.2", "1.2.3-rc", "1.2.3-rc.1.2", "1.2.3\n", "1.2.3+sha",
                        "1.2.3-beta.1", "01.2.3", "1.2.3-rc.01", "1.2.3;exit 0", "1.٢.3", ""):
            with self.subTest(version=version):
                with self.assertRaises(ValueError):
                    checks.check_version(version)

    def test_workspace_package_and_binary_must_agree(self):
        version = checks.workspace(checks.ROOT)["package"]["version"]
        wrong = "1" + version
        with self.assertRaisesRegex(ValueError, "workspace version"):
            checks.check_cargo(wrong)
        metadata = {"packages": [{"name": "teams-mcp", "version": wrong}]}
        with patch("subprocess.check_output", return_value=json.dumps(metadata)) as command:
            with self.assertRaisesRegex(ValueError, "package version"):
                checks.check_cargo(version)
            self.assertIn("--locked", command.call_args.args[0])
        with patch("subprocess.check_output", return_value=f"teams-mcp {wrong}\n"):
            with self.assertRaisesRegex(RuntimeError, "--version"):
                packager.check_cli("teams-mcp", version)

    def test_unverified_helper_must_deny_token_and_start_without_output(self):
        for status, output, error in [(0, "", ""), (1, "secret", "teams-mcp: login_required\n"),
                                      (1, "", "teams-mcp: owner_unavailable\n")]:
            with self.subTest(status=status, error=error), patch("subprocess.run") as run:
                run.return_value.returncode = status
                run.return_value.stdout = output
                run.return_value.stderr = error
                with self.assertRaisesRegex(RuntimeError, "verification"):
                    packager.check_denied("teams-mcp", {}, ["menu-token"])


class ImageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.image = self.root / "Teams-MCP-1.2.3-macOS-arm64.dmg"
        self.image.write_bytes(b"synthetic release")
        self.digest = checks.sha256(self.image)

    def verify(self, nightly=False):
        return checks.verify_image(self.root, "1.2.3", nightly, self.digest)

    def test_one_verified_image_per_channel(self):
        asset = self.verify()
        self.assertEqual((asset.name, asset.size, asset.digest),
                         (self.image.name, len(b"synthetic release"), self.digest))
        with self.assertRaises(ValueError):
            self.verify(nightly=True)
        self.image.rename(self.root / "Teams-MCP-Nightly-1.2.3-macOS-arm64.dmg")
        self.assertEqual(self.verify(nightly=True).digest, self.digest)

    def test_wrong_version_extra_file_and_changed_bytes_are_rejected(self):
        extra = self.root / "checksum.sha256"
        extra.touch()
        with self.assertRaises(ValueError):
            self.verify()
        extra.unlink()
        with self.assertRaises(ValueError):
            checks.verify_image(self.root, "1.2.4", False, self.digest)
        self.image.write_bytes(b"replacement")
        with self.assertRaises(ValueError):
            self.verify()

    def test_no_empty_image_or_symlink(self):
        self.image.write_bytes(b"")
        self.digest = checks.sha256(self.image)
        with self.assertRaises(ValueError):
            self.verify()
        self.image.unlink()
        self.image.symlink_to(Path(__file__).resolve())
        self.digest = checks.sha256(self.image)
        with self.assertRaises(ValueError):
            self.verify()
