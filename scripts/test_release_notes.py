"""Small Git histories for the first release, subsequent releases and RCs."""

import hashlib
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import Mock, patch

import release_notes as notes
from release_api import GitHub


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
        previous, base = notes.previous_release([release("v8.0.0", "2026-01-01")], end)
        self.assertEqual((previous, base), (None, self.fork))
        body = notes.generate(self.api, "1.0.0", end, previous, base)
        self.api.generate_notes.assert_not_called()
        self.assertEqual(body.count("Change 2"), 1)
        for text in ("New features", "Other changes", "Change 3", "Direct fix", "48:notes",
                     "teams-mcp-1.0.0-aarch64-apple-darwin.tar.gz", self.fork, end):
            self.assertIn(text, body)
        for text in ("Change 4", "Old desktop", "Fork point", "Introduce server"):
            self.assertNotIn(text, body)

    def test_first_category_wins(self):
        breaking = pull(10, "feat")
        breaking["labels"].append({"name": "breaking"})
        text = notes.first_notes({10: breaking, 11: pull(11, "fix"), 12: pull(12, "docs")}, "https://example.invalid")
        self.assertIn("Breaking changes", text)
        self.assertIn("Fixes", text)
        self.assertIn("Documentation", text)
        self.assertNotIn("New features", text)

    def test_instructions_stop_on_a_bad_checksum_or_extraction_error(self):
        body = notes.generate(self.api, "1.0.0", self.server, None, self.fork)
        commands = body.split("```sh\n", 1)[1].split("```", 1)[0]
        archive = self.root / notes.archive_name("1.0.0")
        checksum = Path(str(archive) + ".sha256")
        stale = self.root / archive.name.removesuffix(".tar.gz") / "teams-mcp"
        stale.parent.mkdir()
        stale.write_text("#!/bin/sh\ntouch stale-executed\n")
        stale.chmod(0o755)
        with tarfile.open(archive, "w:gz") as tar:
            tar.addfile(tarfile.TarInfo("extraction-ran"))
        for error in ("checksum", "extraction"):
            if error == "extraction":
                archive.write_bytes(b"corrupted archive")
            digest = "0" * 64 if error == "checksum" else hashlib.sha256(archive.read_bytes()).hexdigest()
            checksum.write_text(f"{digest}  {archive.name}\n")
            result = subprocess.run(["sh", "-c", commands], cwd=self.root, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse((self.root / "extraction-ran").exists())
            self.assertFalse((self.root / "stale-executed").exists())

    def test_stable_and_rc_share_reachable_stable_base_and_ignore_newer_main(self):
        self.git("tag", "-a", "v1.0.0", "-m", "stable")
        self.commit("RC changes")
        self.git("tag", "v1.1.0-rc.1")
        selected = self.commit("Selected change")
        self.commit("Too late for this release")
        self.git("tag", "v1.2.0")
        records = [release("v1.2.0", "2026-03-01"), release("v8.0.0", "2026-04-01"),
                   release("v1.1.0-rc.1", "2026-02-01", prerelease=True),
                   release("v1.0.0", "2026-01-01"), release("v1.1.0", None, draft=True)]
        previous, base = notes.previous_release(records, selected)
        self.assertEqual((previous, base), ("v1.0.0", self.server))
        self.api.generate_notes.return_value = "Generated by GitHub"
        for version in ("1.1.0-rc.2", "1.1.0"):
            body = notes.generate(self.api, version, selected, previous, base)
            self.api.generate_notes.assert_called_with("v" + version, selected, "v1.0.0")
            self.assertIn("Generated by GitHub", body)
            self.assertIn("RC changes", body)
            self.assertIn("Selected change", body)
            self.assertNotIn("Too late for this release", body)

    def test_technical_tag_must_match_exact_fork_point(self):
        self.git("tag", "mcp-base")
        with self.assertRaisesRegex(ValueError, "fork point"):
            notes.previous_release([], self.server)
        self.git("tag", "-f", "mcp-base", self.fork)
        self.assertEqual(notes.previous_release([], self.server), ("mcp-base", self.fork))

    def test_github_note_generator_receives_both_endpoints_and_rejects_empty_response(self):
        api = GitHub("demo/server", "fixture")
        with patch.object(api, "_request", return_value={"body": "   "}) as request:
            with self.assertRaisesRegex(ValueError, "empty"):
                api.generate_notes("v1.0.0", self.server, "mcp-base")
        request.assert_called_once_with("releases/generate-notes", method="POST", body={
            "tag_name": "v1.0.0", "target_commitish": self.server,
            "previous_tag_name": "mcp-base", "configuration_file_path": ".github/release.yml",
        })


if __name__ == "__main__":
    unittest.main()
