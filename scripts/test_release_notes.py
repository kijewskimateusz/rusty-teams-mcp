"""Small Git histories for the first release, subsequent releases and RCs."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

import release_notes as notes
from release_build import Candidate
from release_checks import Asset


def release(tag, date, draft=False, prerelease=False):
    return {"tag_name": tag, "published_at": date, "draft": draft, "prerelease": prerelease}


def pull(number, label=None):
    return {"number": number, "merged_at": "2026-01-01", "title": f"Change {number}",
            "labels": [{"name": label}] if label else [],
            "base": {"ref": "main", "repo": {"full_name": "demo/server"}}}


class HistoryTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        (self.root / ".github").mkdir()
        for filename in ("release.yml", "release-notes.md"):
            shutil.copyfile(notes.ROOT / ".github" / filename, self.root / ".github" / filename)
        self.enterContext(patch.object(notes, "ROOT", self.root))
        self.git("init", "-q", "--initial-branch=main")
        self.git("config", "user.name", "Fixture")
        self.git("config", "user.email", "fixture@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "tag.gpgsign", "false")
        self.git("config", "core.hooksPath", "/dev/null")
        self.commit("Old desktop")
        self.git("tag", "v8.0.0")
        self.fork = self.commit("Fork point")
        self.enterContext(patch.object(notes, "FORK", self.fork))
        manifest = self.root / "crates/teams-mcp/Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text('[package]\nname = "teams-mcp"\n')
        self.git("add", "crates")
        self.server = self.commit("Introduce server")
        self.api = Mock(repository="demo/server")
        self.api.pulls.return_value = []
        self.api.tag_sha.side_effect = lambda tag: self.git("rev-parse", f"refs/tags/{tag}^{{commit}}")
        self.asset = Asset(Path("Teams-MCP-1.0.0-macOS-arm64.dmg"), 1234, "a" * 64)

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def commit(self, title):
        self.git("commit", "-q", "--allow-empty", "-m", title)
        return self.git("rev-parse", "HEAD")

    def test_first_notes_deduplicate_merged_prs_and_keep_unlabelled_and_direct_changes(self):
        first = self.commit("Another commit in the same PR")
        second = self.commit("No label")
        end = self.commit("Direct fix")
        prs = {self.server: [pull(2, "feature")], first: [pull(2, "feature")],
               second: [pull(3)], end: [{**pull(4), "merged_at": None}]}
        self.api.pulls.side_effect = lambda sha: prs.get(sha, [])
        candidate = Candidate(end, "1.0.0", "v1.0.0")
        self.api.releases.return_value = [release("v8.0.0", "2026-01-01")]
        previous, base = notes.previous_release(self.api, candidate)
        self.assertEqual((previous, base), (None, self.fork))
        body = notes.generate(self.api, candidate, self.asset)
        self.api.generate_notes.assert_not_called()
        self.assertEqual(body.count("Change 2"), 1)
        for text in ("New features", "Other changes", "Change 3", "Direct fix", "48:notes",
                     self.asset.name, self.asset.digest, self.fork, end):
            self.assertIn(text, body)
        for text in ("Change 4", "Old desktop", "Fork point", "Introduce server"):
            self.assertNotIn(text, body)

    def test_first_category_wins(self):
        breaking = pull(10, "feat")
        breaking["labels"].append({"name": "breaking"})
        text = notes.grouped_notes({10: breaking, 11: pull(11, "fix"), 12: pull(12, "docs")}, "https://example.invalid")
        self.assertIn("Breaking changes", text)
        self.assertIn("Fixes", text)
        self.assertIn("Documentation", text)
        self.assertNotIn("New features", text)

    def test_previous_zero_x_release_includes_prereleases_but_not_rc_or_other_branches(self):
        self.git("tag", "-a", "v0.11.0", "-m", "published")
        fix = self.commit("In a PR targeting an experimental branch")
        self.git("tag", "v0.12.0-rc.1")
        selected = self.commit("Direct fix")
        self.git("tag", "v0.12.0")
        self.commit("Different branch")
        self.git("tag", "v1.0.0")
        self.api.releases.return_value = [
            release("v0.11.0", "2026-01-01", prerelease=True),
            release("v0.12.0-rc.1", "2026-02-01", prerelease=True),
            release("v0.12.0", "2026-03-01", prerelease=True),
            release("v1.0.0", "2026-04-01"), release("v8.0.0", "2026-05-01"),
            release("v0.13.0", None, draft=True), release("nightly-20260101-abc1234", "2026-03-02"),
        ]
        candidate = Candidate(selected, "0.12.0", "v0.12.0")
        self.assertEqual(notes.previous_release(self.api, candidate), ("v0.11.0", self.server))
        pr = pull(10, "fix")
        pr["base"]["ref"] = "experiment"
        self.api.pulls.side_effect = lambda sha: [pr] if sha == fix else []
        body = notes.generate(self.api, candidate, self.asset)
        for text in ("v0.11.0", "Fixes", "Change 10", "Direct fix"):
            self.assertIn(text, body)
        for text in ("Different branch", "In a PR targeting", "Introduce server"):
            self.assertNotIn(text, body)

    def test_nightly_at_a_release_commit_still_has_instructions_and_a_checksum(self):
        self.git("tag", "v0.11.0")
        self.api.releases.return_value = [release("v0.11.0", "2026-02-01", prerelease=True)]
        nightly = Candidate(self.server, "0.11.0", "nightly-20260101-abc1234")
        body = notes.generate(self.api, nightly, self.asset)
        self.assertIn("No changes since v0.11.0", body)
        self.assertIn("Teams MCP Nightly.app", body)
        self.assertNotIn(".tar.gz", body)

    def test_checksum_command_verifies_only_the_named_image(self):
        self.api.releases.return_value = []
        candidate = Candidate(self.server, "1.0.0", "v1.0.0")
        asset = Asset(self.root / self.asset.name, 3,
                      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        body = notes.generate(self.api, candidate, asset)
        commands = body.split("```sh\n", 1)[1].split("```", 1)[0]
        for data, succeeds in [(b"abc", True), (b"other", False)]:
            asset.path.write_bytes(data)
            result = subprocess.run(["sh", "-c", commands], cwd=self.root, capture_output=True)
            self.assertEqual(result.returncode == 0, succeeds, result.stderr)
