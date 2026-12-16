"""Integration tests with a GitHub API double. All assets and releases stay local."""

from copy import deepcopy
import hashlib
import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

import prepare_release as workflow
from release_api import GitHub
from release_checks import Asset, VERSION, archive_name, sha256


class LocalGitHub(GitHub):
    def __init__(self):
        super().__init__("demo/server", "fixture")
        self.records = []
        self.files = []
        self.tag_taken = False
        self.writes = []
        self.fail_checksum = False
        self.next_id = 100

    def _request(self, path, *, method="GET", body=None, upload=None, download=False):
        endpoint = path.split("?")[0]
        if method == "GET":
            if endpoint == "releases":
                return deepcopy(self.records)
            if endpoint.startswith("git/ref/tags/"):
                if not self.tag_taken:
                    raise HTTPError(path, 404, "not found", {}, None)
                return {"ref": path}
            if endpoint == "releases/100":
                return deepcopy(self.records[0])
            if endpoint == "releases/100/assets":
                return deepcopy(self.files)
        self.writes.append((method, endpoint))
        if method == "POST" and endpoint == "releases":
            assert body["draft"] is True
            record = dict(body, id=self.next_id, html_url="https://github.com/demo/server/releases/100")
            self.records.append(record)
            return deepcopy(record)
        if method == "POST" and endpoint == "releases/100/assets":
            assert path.endswith("?name=" + upload.name)
            if self.fail_checksum and upload.name.endswith(".sha256"):
                raise OSError("upload interrupted")
            self.files.append(dict(id=10 + len(self.files), name=upload.name, size=upload.size,
                                   digest="sha256:" + upload.digest, state="uploaded"))
            return self.files[-1]
        if method == "PATCH" and endpoint == "releases/100":
            assert set(body) == {"name"}
            self.records[0].update(body)
            return deepcopy(self.records[0])
        raise AssertionError(f"Unexpected {method} {path}")


class DraftTests(unittest.TestCase):
    def setUp(self):
        self.api = LocalGitHub()
        self.candidate = workflow.Candidate("1.2.3", "a" * 40, False)
        self.assets = (Asset(Path("test.tar.gz"), 101, "c" * 64),
                       Asset(Path("test.tar.gz.sha256"), 82, "d" * 64))
        self.base = self.enterContext(patch.object(workflow, "previous_release", return_value=(None, "b" * 40)))
        self.generate = self.enterContext(patch.object(workflow, "generate", return_value="Release notes"))
        self.summary = io.StringIO()

    def prepare(self):
        self.summary = io.StringIO()
        workflow.prepare(self.api, self.candidate, self.assets, self.summary)
        return self.summary.getvalue()

    def test_entry_points_only_proceed_with_the_pinned_commit_and_build_digest(self):
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work) / "package"
            folder.mkdir()
            archive = folder / archive_name(VERSION)
            archive.write_bytes(b"synthetic release")
            digest = sha256(archive)
            (folder / (archive.name + ".sha256")).write_text(f"{digest}  {archive.name}\n")
            summary = Path(work) / "summary"
            env = dict(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_REF="refs/heads/main",
                       GITHUB_REF_PROTECTED="true", RELEASE_VERSION=VERSION, GITHUB_SHA=self.candidate.sha,
                       DRY_RUN="true", GITHUB_REPOSITORY="demo/server", GITHUB_TOKEN="fixture",
                       GITHUB_STEP_SUMMARY=str(summary), ARCHIVE_SHA256=digest)
            self.enterContext(patch.dict(os.environ, env))
            self.enterContext(patch.object(workflow, "GitHub", return_value=self.api))
            self.enterContext(patch.object(workflow, "git", return_value=self.candidate.sha))
            reachable = self.enterContext(patch.object(workflow, "ancestor", return_value=True))
            with patch("sys.argv", ["prepare_release.py", "check"]):
                workflow.main()
            with patch("sys.argv", ["prepare_release.py", "prepare", "--assets", str(folder)]):
                workflow.main()
                self.assertIn("Preview only", summary.read_text())
                os.environ["DRY_RUN"] = "false"
                reachable.return_value = False
                with self.assertRaisesRegex(ValueError, "still on main"):
                    workflow.main()
                reachable.return_value = True
                with patch.dict(os.environ, ARCHIVE_SHA256="0" * 64):
                    with self.assertRaisesRegex(ValueError, "build job"):
                        workflow.main()
                self.assertEqual(self.api.writes, [])
                workflow.main()
            self.assertIn("Ready for manual review", summary.read_text())
            self.assertEqual(len(self.api.files), 2)

    def test_preview_has_hashes_and_range_without_writes(self):
        self.candidate = workflow.Candidate("1.2.3", "a" * 40, True)
        summary = self.prepare()
        for value in ("Preview only", "Release notes", "a" * 40, "b" * 40, "c" * 64, "d" * 64, "101", "82"):
            self.assertIn(value, summary)
        self.assertEqual(self.api.writes, [])

    def test_preview_never_includes_manual_draft_edits_in_a_public_summary(self):
        self.prepare()
        self.api.records[0]["body"] += "\nPrivate migration draft"
        self.api.writes.clear()
        self.candidate = workflow.Candidate("1.2.3", "a" * 40, True)
        self.generate.return_value = "Fresh public preview"
        summary = self.prepare()
        self.assertIn("Fresh public preview", summary)
        self.assertNotIn("Private migration draft", summary)
        self.assertIn("Private migration draft", self.api.records[0]["body"])
        self.assertEqual(self.api.writes, [])

    def test_rc_keeps_the_selected_commit_and_never_becomes_latest(self):
        self.candidate = workflow.Candidate("1.2.3-rc.1", "a" * 40, False)
        summary = self.prepare()
        release, = self.api.records
        self.assertTrue(release["draft"] and release["prerelease"])
        self.assertEqual(release["make_latest"], "false")
        self.assertEqual(release["target_commitish"], "a" * 40)
        self.assertEqual(release["tag_name"], "v1.2.3-rc.1")
        self.assertIn(release["html_url"], summary)
        self.assertIn("Ready for manual review", summary)

    def test_interrupted_upload_resumes_only_missing_file_and_preserves_notes(self):
        self.api.fail_checksum = True
        with self.assertRaisesRegex(OSError, "interrupted"):
            self.prepare()
        self.assertIn("Incomplete", self.summary.getvalue())
        record, = self.api.records
        self.assertTrue(record["draft"])
        self.assertFalse(record["prerelease"])
        self.assertIn("INCOMPLETE", record["name"])
        self.assertEqual(len(self.api.files), 1)
        record["body"] += "\nHand-written migration guide"
        self.api.fail_checksum = False
        self.api.writes.clear()
        self.prepare()
        self.assertIn("Hand-written migration guide", record["body"])
        self.assertEqual(self.api.writes, [("POST", "releases/100/assets"), ("PATCH", "releases/100")])
        self.assertEqual(record["name"], "teams-mcp v1.2.3")
        self.api.writes.clear()
        self.prepare()
        self.assertEqual(self.api.writes, [])
        self.generate.assert_called_once()

    def test_missing_remote_digest_is_recomputed(self):
        self.prepare()
        self.api.files[0]["digest"] = None
        with patch.object(self.api, "download_digest", return_value=self.assets[0].digest) as download:
            self.prepare()
            download.assert_called_with(10)
        with patch.object(self.api, "download_digest", return_value="0" * 64):
            with self.assertRaisesRegex(ValueError, "checksum"):
                self.prepare()

    def test_incomplete_or_conflicting_uploads_are_never_overwritten(self):
        self.prepare()
        self.api.writes.clear()
        good = deepcopy(self.api.files)
        for changes in ({"state": "starter"}, {"name": "other"}, {"size": 0}, {"digest": "sha256:wrong"}):
            self.api.files = [{**good[0], **changes}, good[1]]
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.prepare()
        self.api.files = good + good
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.prepare()
        self.assertEqual(self.api.writes, [])

    def test_conflicting_tag_sha_identity_or_other_draft_stops_writes(self):
        self.prepare()
        self.api.writes.clear()
        record, = self.api.records
        for changes in ({"draft": False}, {"target_commitish": "e" * 40}, {"tag_name": "v1.2.4"},
                        {"body": "unmanaged draft"}, {"prerelease": True}):
            self.api.records = [{**record, **changes}]
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.prepare()
        self.api.records = [record, record]
        with self.assertRaisesRegex(ValueError, "Multiple"):
            self.prepare()
        self.api.records = [record]
        with patch.object(self.api, "release", return_value={**record, "id": 101}):
            with self.assertRaisesRegex(ValueError, "identity"):
                self.prepare()
        self.api.tag_taken = True
        with self.assertRaisesRegex(ValueError, "already in use"):
            self.prepare()
        self.assertEqual(self.api.writes, [])

    def test_no_upload_even_for_an_empty_draft_if_the_archive_changed(self):
        with patch.object(self.api, "upload", side_effect=OSError("interrupted")):
            with self.assertRaises(OSError):
                self.prepare()
        self.api.writes.clear()
        self.assets = (Asset(self.assets[0].path, 101, "9" * 64), self.assets[1])
        with self.assertRaisesRegex(ValueError, "package changed"):
            self.prepare()
        self.assertEqual(self.api.writes, [])

    def test_generator_failure_and_racing_tag_or_draft_abort_before_creation(self):
        self.generate.side_effect = OSError("generator down")
        with self.assertRaisesRegex(OSError, "generator down"):
            self.prepare()
        self.generate.side_effect = None
        with patch.object(self.api, "tag_exists", side_effect=[False, True]):
            with self.assertRaisesRegex(ValueError, "already in use"):
                self.prepare()
        other = dict(draft=True, tag_name="v1.2.3", target_commitish="a" * 40, prerelease=False)
        with patch.object(self.api, "releases", side_effect=[[], [other]]):
            with self.assertRaisesRegex(ValueError, "state changed"):
                self.prepare()
        self.assertEqual(self.api.writes, [])

    def test_publication_during_upload_stops_the_next_write(self):
        def publish(*args):
            self.api.records[0]["draft"] = False
        with patch.object(self.api, "upload", side_effect=publish) as upload:
            with self.assertRaisesRegex(ValueError, "published"):
                self.prepare()
            upload.assert_called_once()

    def test_publication_during_asset_lookup_prevents_renaming_a_published_release(self):
        self.prepare()
        self.api.files.pop()
        self.api.writes.clear()

        def publish(release_id):
            self.api.records[0]["draft"] = False
            return self.api.files

        with patch.object(self.api, "assets", side_effect=publish):
            with self.assertRaisesRegex(ValueError, "published"):
                self.prepare()
        self.assertEqual(self.api.writes, [])

    def test_asset_loss_during_final_rename_restores_the_warning_and_blocks_readiness(self):
        rename = self.api.rename

        def remove_asset(release_id, name):
            if not name.startswith(workflow.INCOMPLETE):
                self.api.files.pop()
            return rename(release_id, name)

        with patch.object(self.api, "rename", side_effect=remove_asset):
            with self.assertRaisesRegex(ValueError, "disappeared"):
                self.prepare()
        self.assertIn("INCOMPLETE", self.api.records[0]["name"])
        self.assertNotIn("Ready for manual review", self.summary.getvalue())

    def test_a_missing_upload_acknowledgement_never_marks_a_draft_ready(self):
        with patch.object(self.api, "upload"):
            with self.assertRaisesRegex(ValueError, "Incomplete set"):
                self.prepare()
        self.assertIn("INCOMPLETE", self.api.records[0]["name"])
        self.assertNotIn("Ready for manual review", self.summary.getvalue())


class ApiTests(unittest.TestCase):
    def test_paginated_release_listing_and_tag_lookup_fail_closed(self):
        api = GitHub("demo/server", "fixture")
        with patch.object(api, "_request", side_effect=[list(range(100)), [100]]) as request:
            self.assertEqual(api.releases(), list(range(101)))
            request.assert_called_with("releases?per_page=100&page=2")
        with patch.object(api, "_request", side_effect=HTTPError("/", 403, "", {}, None)):
            with self.assertRaises(HTTPError):
                api.tag_exists("v1.2.3")

    def test_download_redirect_will_not_forward_credentials(self):
        api = GitHub("demo/server", "fixture")
        data = b"synthetic release"
        with patch("release_api.urlopen", return_value=io.BytesIO(data)) as open_request:
            self.assertEqual(api.download_digest(100), hashlib.sha256(data).hexdigest())
            request = open_request.call_args.args[0]
            self.assertEqual(request.get_header("Accept"), "application/octet-stream")
            self.assertNotIn("Authorization", request.headers)
            self.assertTrue(request.has_header("Authorization"))

    def test_upload_checks_bytes_and_uses_the_release_id(self):
        api = GitHub("demo/server", "fixture")
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / "fixture.tar.gz"
            path.write_bytes(b"file")
            asset = Asset(path, 4, hashlib.sha256(b"file").hexdigest())
            with patch("release_api.urlopen", return_value=io.BytesIO(b"{}")) as open_request:
                api.upload(143, asset)
                request = open_request.call_args.args[0]
                self.assertEqual(request.full_url, "https://uploads.github.com/repos/demo/server/releases/143/assets?name=fixture.tar.gz")
                self.assertEqual(request.data, b"file")
                path.write_bytes(b"other")
                with self.assertRaisesRegex(ValueError, "changed"):
                    api.upload(143, asset)
                open_request.assert_called_once()


if __name__ == "__main__":
    unittest.main()
