"""Platform checks run before the packager starts the extracted server."""

from importlib import import_module
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

packager = import_module("package-teams-mcp")


class PackageTests(unittest.TestCase):
    def test_staged_workspace_keeps_the_cargo_target_guard(self):
        with tempfile.TemporaryDirectory() as temp:
            stage = Path(temp) / "standalone"
            packager.stage(stage)
            guard = Path("crates/teams-mcp/build.rs")
            self.assertEqual((stage / guard).read_bytes(), (packager.ROOT / guard).read_bytes())

    def test_requires_native_mac_and_toolchain(self):
        for system, machine in [("linux", "arm64"), ("darwin", "x86_64")]:
            with self.subTest(system=system, machine=machine), \
                    patch.object(packager.sys, "platform", system), \
                    patch.object(packager.platform, "machine", return_value=machine), \
                    self.assertRaisesRegex(RuntimeError, "Apple Silicon"):
                packager.check_host()
        with patch.object(packager.sys, "platform", "darwin"), \
                patch.object(packager.platform, "machine", return_value="arm64"), \
                patch.object(packager.subprocess, "check_output", return_value="host: x86_64-apple-darwin\n"), \
                self.assertRaisesRegex(RuntimeError, "aarch64-apple-darwin"):
            packager.check_host()

    def test_rejects_intel_and_universal_binaries_before_launch(self):
        for archs in ("x86_64", "x86_64 arm64", "arm64 x86_64"):
            with self.subTest(archs=archs), \
                    patch.object(packager.subprocess, "check_output", return_value=archs) as inspect, \
                    self.assertRaisesRegex(RuntimeError, "arm64-only"):
                packager.check_binary("teams-mcp")
            inspect.assert_called_once_with(["lipo", "-archs", "teams-mcp"], text=True)

    def test_requires_system_libraries_even_for_native_binaries(self):
        linked = "teams-mcp:\n\t/opt/homebrew/lib/example.dylib (compatibility version 1.0.0)\n"
        with patch.object(packager.subprocess, "check_output", side_effect=["arm64\n", linked]), \
                self.assertRaisesRegex(RuntimeError, "Unbundled"):
            packager.check_binary("teams-mcp")


if __name__ == "__main__":
    unittest.main()
