"""Run Task against a temporary Git repository, synthetic DMGs and a local gh double."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from release_api import GitHub
from release_checks import ROOT
from release_notes import FORK


class TaskTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="release test ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.git("init", "-q", "--initial-branch=main")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "fixture@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "core.hooksPath", "/dev/null")
        self.git("remote", "add", "origin", "git@github.com:demo/server.git")
        self.git("commit", "-qm", "Synthetic fork", "--allow-empty")
        fork = self.git("rev-parse", "HEAD")
        self.sha = self.commit("0.12.0")
        self.git("branch", "feature")
        (self.root / "untracked").touch()
        shutil.copy(ROOT / "Taskfile.yml", self.root)
        (self.root / ".github").mkdir()
        for name in ("release.yml", "release-notes.md"):
            shutil.copy(ROOT / ".github" / name, self.root / ".github")
        (self.root / "scripts").mkdir()
        for script in (ROOT / "scripts").glob("*.py"):
            if not script.name.startswith("test_"):
                (self.root / "scripts" / script.name).write_text(script.read_text().replace(FORK, fork))
        self.bin = self.root / "bin"
        self.bin.mkdir()
        (self.bin / "python3").symlink_to(sys.executable)
        for command in ("gh", "task", "cargo"):
            shutil.copy(ROOT / "scripts/fixtures/release_cli.py", self.bin / command)
            (self.bin / command).chmod(0o755)
        self.state = self.root / "state.json"
        self.data = {"builds": [], "writes": [], "assets": [], "id": 100}

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def commit(self, version):
        (self.root / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{version}"\n')
        self.git("add", "Cargo.toml")
        self.git("commit", "-qm", "Direct fix")
        return self.git("rev-parse", "HEAD")

    def task(self, *args, failure=None, succeeds=True):
        self.data["failure"] = failure
        self.state.write_text(json.dumps(self.data))
        env = dict(os.environ, PATH=f"{self.bin}{os.pathsep}{os.environ['PATH']}",
                   FIXTURE_STATE=str(self.state), GH_TOKEN="synthetic", GITHUB_TOKEN="synthetic",
                   TEAMS_MCP_HOME="synthetic", TEAMS_MCP_LINUX_TESTS="1")
        for key in ("TAG", "REF", "WORKSPACE"):
            env.pop(key, None)
        result = subprocess.run([shutil.which("task"), *args], cwd=self.root, env=env,
                                text=True, capture_output=True, timeout=30)
        self.data = json.loads(self.state.read_text())
        self.assertEqual(result.returncode == 0, succeeds, result.stdout + result.stderr)
        self.assertFalse(list((self.root / "dist").glob(".release-*")))
        return result.stdout + result.stderr

    def test_build_uses_one_commit_despite_dirty_tree_and_branch_move(self):
        self.commit("1.0.0")
        (self.root / "Cargo.toml").write_text("dirty")
        output = self.task("build", "REF=feature", "TAG=nightly", failure="move")
        self.assertNotEqual(self.git("rev-parse", "feature"), self.sha)
        self.assertIn(self.sha, output)
        self.assertEqual(self.data["builds"], ["0.12.0"])
        self.assertEqual(self.data["writes"], [])
        self.assertTrue((self.root / "dist" / self.sha / "Teams-MCP-Nightly-0.12.0-macOS-arm64.dmg").is_file())

    def test_one_call_publishes_a_verified_image_and_tag(self):
        output = self.task("publish", "TAG=v0.12.0")
        release = self.data["release"]
        asset, = self.data["assets"]
        self.assertTrue(release["prerelease"])
        self.assertFalse(release["draft"])
        self.assertIn(release["html_url"], output)
        self.assertIn(asset["digest"][7:], release["body"])
        self.assertIn("Direct fix", release["body"])
        self.assertEqual(asset["name"], "Teams-MCP-0.12.0-macOS-arm64.dmg")
        self.assertEqual(self.data["sha"], self.sha)
        self.assertEqual(self.data["tag"], "v0.12.0")
        self.assertEqual(self.data["writes"], [
            "POST releases", "POST releases/101/assets", "POST git/refs", "PATCH releases/101",
        ])

    def test_publishing_requires_an_explicit_matching_version(self):
        for args in ([], ["TAG="], ["TAG=v0.12.1"], ["TAG=nightly-fake"], ["REF=--version", "TAG=nightly"]):
            with self.subTest(args=args):
                self.task("publish", *args, succeeds=False)
        self.assertEqual(self.data["builds"], [])
        self.assertEqual(self.data["writes"], [])

    def test_tag_conflict_including_short_sha_collision_leaves_remote_untouched(self):
        self.data.update(tag="v0.12.0", sha=self.sha[:7] + "b" * 33)
        self.assertIn("points to", self.task("publish", "TAG=v0.12.0", succeeds=False))
        self.assertEqual(self.data["builds"], [])
        self.assertEqual(self.data["writes"], [])

    def test_missing_source_and_failed_ref_lookup_stop_before_build(self):
        for failure in ("missing-commit", "permission"):
            self.task("publish", "TAG=nightly", failure=failure, succeeds=False)
        self.assertEqual(self.data["builds"], [])
        self.assertEqual(self.data["writes"], [])

    def test_complete_stable_release_is_protected(self):
        self.commit("1.0.0")
        self.task("publish", "TAG=v1.0.0", failure="no_digest")
        self.assertFalse(self.data["release"]["prerelease"])
        self.data["writes"].clear()
        self.assertIn("already published", self.task("publish", "TAG=v1.0.0", succeeds=False))
        self.assertEqual(self.data["builds"], ["1.0.0"])
        self.assertEqual(self.data["writes"], [])

    def test_verified_nightly_returns_the_same_link_after_a_lost_response(self):
        self.task("publish", "TAG=nightly", failure="lost response", succeeds=False)
        release = self.data["release"]
        self.assertFalse(release["draft"])
        self.assertTrue(release["prerelease"])
        self.assertTrue(self.data["tag"].startswith("nightly-"))
        self.data["writes"].clear()
        self.assertIn(release["html_url"], self.task("publish", "TAG=nightly"))
        self.assertEqual(self.data["builds"], ["0.12.0"])
        self.assertEqual(self.data["writes"], [])

    def test_incomplete_published_nightly_is_replaced_for_the_same_commit(self):
        self.task("publish", "TAG=nightly")
        self.data["assets"].clear()
        self.data["writes"].clear()
        self.task("publish", "TAG=nightly")
        self.assertEqual(self.data["release"]["id"], 102)
        self.assertEqual(self.data["builds"], ["0.12.0", "0.12.0"])
        self.assertEqual(self.data["writes"][0], "DELETE releases/101")
        self.assertNotIn("POST git/refs", self.data["writes"])

    def test_incomplete_upload_is_replaced_but_only_after_reverification(self):
        self.data.update(tag="v0.12.0", sha=self.sha)
        self.task("publish", "TAG=v0.12.0", failure="interrupt", succeeds=False)
        previous = self.data["release"]
        self.assertTrue(previous["draft"])
        self.data["writes"].clear()
        for failure in ("build", "changed", "notes"):
            with self.subTest(failure=failure):
                self.task("publish", "TAG=v0.12.0", failure=failure, succeeds=False)
                self.assertEqual(self.data["release"], previous)
                self.assertEqual(self.data["writes"], [])
        self.task("publish", "TAG=v0.12.0")
        self.assertEqual(self.data["writes"], [
            "DELETE releases/101", "POST releases", "POST releases/102/assets", "PATCH releases/102",
        ])

    def test_tagless_draft_allows_a_different_commit(self):
        self.task("publish", "TAG=v0.12.0", failure="interrupt", succeeds=False)
        self.git("commit", "-qm", "Second fix", "--allow-empty")
        self.task("publish", "TAG=v0.12.0")
        self.assertEqual(self.data["sha"], self.git("rev-parse", "HEAD"))
        self.assertFalse(self.data["release"]["draft"])

    def test_unrelated_assets_or_release_notes_never_authorize_deletion(self):
        self.task("publish", "TAG=v0.12.0")
        self.data["writes"].clear()
        self.data["assets"].append({"name": "another-file"})
        self.assertIn("unrelated assets", self.task("publish", "TAG=v0.12.0", succeeds=False))
        self.data["release"]["body"] = "Notes from another format"
        self.assertIn("outside this process", self.task("publish", "TAG=v0.12.0", succeeds=False))
        self.assertEqual(self.data["writes"], [])

    def test_bad_upload_and_concurrent_changes_leave_only_a_draft(self):
        for failure in ("missing", "extra", "name", "state", "size", "digest", "race",
                        "tag_moved", "asset_removed", "notes_edited"):
            with self.subTest(failure=failure):
                self.data = {"builds": [], "writes": [], "assets": [], "id": 100}
                self.task("publish", "TAG=v0.12.0", failure=failure, succeeds=False)
                self.assertTrue(self.data["release"]["draft"])
                self.assertNotIn("PATCH releases/101", self.data["writes"])
                if failure not in ("tag_moved", "asset_removed", "notes_edited"):
                    self.assertNotIn("POST git/refs", self.data["writes"])


class ReadTests(unittest.TestCase):
    def test_annotated_tag_is_compared_by_commit_and_prefixes_do_not_match(self):
        api = GitHub("demo/server")
        tag = {"ref": "refs/tags/v1.2.3", "object": {"type": "tag", "sha": "a" * 40}}
        other = {"ref": "refs/tags/v1.2.30", "object": {"type": "commit", "sha": "c" * 40}}
        commit = {"object": {"type": "commit", "sha": "b" * 40}}
        with patch.object(api, "request", side_effect=[json.dumps([[other], [tag]]), json.dumps(commit)]):
            self.assertEqual(api.tag_sha("v1.2.3"), "b" * 40)
        with patch.object(api, "request", return_value=json.dumps([[other]])):
            self.assertIsNone(api.tag_sha("v1.2.3"))
