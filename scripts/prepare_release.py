"""Prepare and verify a release draft for a manually selected revision of main."""

import argparse
from dataclasses import dataclass
import os
from pathlib import Path
import re

from release_api import GitHub
from release_checks import check_version, verify_assets
from release_notes import ancestor, generate, git, previous_release

INCOMPLETE = "[INCOMPLETE - do not publish] "


@dataclass(frozen=True)
class Candidate:
    version: str
    sha: str
    dry_run: bool

    @property
    def tag(self):
        return "v" + self.version

    @classmethod
    def from_actions(cls, env):
        if (env["GITHUB_EVENT_NAME"] != "workflow_dispatch" or env["GITHUB_REF"] != "refs/heads/main"
                or env["GITHUB_REF_PROTECTED"] != "true"):
            raise ValueError("Run Prepare release manually on protected main")
        check_version(env["RELEASE_VERSION"])
        if env["DRY_RUN"] not in ("true", "false"):
            raise ValueError("Specify dry_run explicitly")
        sha = env["GITHUB_SHA"]
        if not re.fullmatch("[0-9a-f]{40}", sha) or git("rev-parse", "HEAD") != sha:
            raise ValueError("Checkout differs from the workflow revision")
        return cls(env["RELEASE_VERSION"], sha, env["DRY_RUN"] == "true")

    def check_remote(self, api):
        releases = api.releases()
        if api.tag_exists(self.tag):
            raise ValueError(f"{self.tag} is already in use")
        drafts = []
        for release in releases:
            if release["draft"]:
                if (release["tag_name"] != self.tag or release["target_commitish"] != self.sha
                        or release["prerelease"] != ("-rc." in self.version)):
                    raise ValueError("Another release draft exists. Review it before preparing this version")
                drafts.append(release)
            elif release["tag_name"] == self.tag:
                raise ValueError(f"{self.tag} is already published")
        if len(drafts) > 1:
            raise ValueError("Multiple draft candidates found")
        return releases, drafts[0] if drafts else None


def missing_assets(api, release_id, assets):
    missing = {item.name: item for item in assets}
    for remote in api.assets(release_id):
        item = missing.pop(remote["name"], None)
        if item is None:
            raise ValueError("Unexpected or duplicate release asset")
        if remote["state"] != "uploaded" or remote["size"] != item.size:
            raise ValueError(f"Incomplete or incorrect upload of {item.name}")
        digest = remote.get("digest") or "sha256:" + api.download_digest(remote["id"])
        if digest != "sha256:" + item.digest:
            raise ValueError(f"GitHub checksum mismatch for {item.name}")
    return list(missing.values())


def checked_draft(api, candidate, release_id, marker):
    _, current = candidate.check_remote(api)
    if not current or current["id"] != release_id:
        raise ValueError("The selected draft has been published, removed or replaced")
    draft = api.release(release_id)
    if (draft["id"] != release_id or not draft["draft"] or draft["tag_name"] != candidate.tag
            or draft["target_commitish"] != candidate.sha or draft["prerelease"] != current["prerelease"]
            or marker not in (draft["body"] or "").splitlines()):
        raise ValueError("Draft identity, revision or verified package changed. Review the draft manually")
    return draft


def mark_incomplete(api, candidate, release_id, marker):
    # Listing or downloading assets may have taken long enough for a manual publication.
    draft = checked_draft(api, candidate, release_id, marker)
    if not draft["name"].startswith(INCOMPLETE):
        api.rename(release_id, INCOMPLETE + draft["name"])


def prepare(api, candidate, assets, summary):
    releases, existing = candidate.check_remote(api)
    previous, base = previous_release(releases, candidate.sha)
    marker = f"<!-- teams-mcp {candidate.tag} {candidate.sha} {base} sha256:{assets[0].digest} -->"
    repo = f"https://github.com/{api.repository}"
    summary.write(f"## teams-mcp {candidate.tag}\n\nCommit `{candidate.sha}`\n\n"
                  f"[Changes from `{previous or base}`]({repo}/compare/{base}...{candidate.sha})\n\n"
                  "Passed offline tests, macOS arm64 build, version and stdio checks.\n\n"
                  "| Asset | Bytes | SHA-256 |\n|---|---:|---|\n")
    for item in assets:
        summary.write(f"| `{item.name}` | {item.size} | `{item.digest}` |\n")
    if existing:
        draft = checked_draft(api, candidate, existing["id"], marker)
    if not existing or candidate.dry_run:
        # Step summaries can be public. Never copy private edits from a draft to Actions.
        notes = generate(api, candidate.version, candidate.sha, previous, base)
        if candidate.dry_run:
            summary.write("\n## Preview only\n\nNo write to tags or releases.\n\n" + notes + "\n")
            return
        # Note generation can take time. A tag or competing draft may have appeared.
        current_releases, other = candidate.check_remote(api)
        if other or previous_release(current_releases, candidate.sha) != (previous, base):
            raise ValueError("Release state changed during preparation. Start a new check")
        draft = api.create_draft(candidate.tag, candidate.sha, INCOMPLETE + "teams-mcp " + candidate.tag,
                                 notes + "\n" + marker)
    release_id = draft["id"]
    summary.write(f"\n[Review draft]({draft['html_url']}) · ID `{release_id}`\n")
    try:
        checked_draft(api, candidate, release_id, marker)
        missing = missing_assets(api, release_id, assets)
        if missing:
            mark_incomplete(api, candidate, release_id, marker)
        for asset in missing:
            checked_draft(api, candidate, release_id, marker)
            api.upload(release_id, asset)
        if missing and missing_assets(api, release_id, assets):
            raise ValueError("Incomplete set of uploaded files")
        draft = checked_draft(api, candidate, release_id, marker)
        if draft["name"].startswith(INCOMPLETE):
            api.rename(release_id, draft["name"].removeprefix(INCOMPLETE))
        final = checked_draft(api, candidate, release_id, marker)
        if final["name"].startswith(INCOMPLETE):
            raise ValueError("Draft still marked incomplete")
        try:
            if missing_assets(api, release_id, assets):
                raise ValueError("An asset disappeared during verification")
        except ValueError:
            mark_incomplete(api, candidate, release_id, marker)
            raise
    except Exception:
        summary.write("\n**Incomplete. Do not publish.** Check the upload and rerun the failed job.\n")
        raise
    summary.write("\n**Ready for manual review.** Both GitHub assets verified. Publish only after review.\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["check", "prepare"])
    parser.add_argument("--assets", type=Path)
    args = parser.parse_args()
    candidate = Candidate.from_actions(os.environ)
    api = GitHub(os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_TOKEN"])
    if args.command == "check":
        candidate.check_remote(api)
        return
    if not args.assets or not ancestor(candidate.sha, "refs/remotes/origin/main"):
        raise ValueError("Expected the tested assets and a selected commit still on main")
    assets = verify_assets(args.assets, candidate.version, os.environ["ARCHIVE_SHA256"])
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
        prepare(api, candidate, assets, summary)


if __name__ == "__main__":
    main()
