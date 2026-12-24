"""Read-only release checks and changelog generation for Taskfile.yml."""

import argparse
from dataclasses import asdict
import json
from pathlib import Path
import re
import subprocess
import sys

from release_api import GitHub
from release_build import Candidate, select
from release_checks import image_name, verify_image
from release_notes import generate, git


def check_tag(api, candidate):
    sha = api.tag_sha(candidate.tag)
    if sha is not None and sha != candidate.sha:
        raise ValueError(f"{candidate.tag} points to {sha}. Select that commit or a new version")
    return sha


def verified(api, remote, name, checksum, size=None):
    if (remote["name"] != name or remote["state"] != "uploaded" or remote["size"] <= 0
            or (size is not None and remote["size"] != size)):
        return False
    digest = remote.get("digest") or "sha256:" + api.download_digest(remote["id"])
    return digest == "sha256:" + checksum


def check_upload(api, release_id, asset):
    files = list(api.assets(release_id))
    if len(files) != 1 or not verified(api, files[0], asset.name, asset.digest, asset.size):
        raise ValueError("Uploaded DMG is incomplete or differs from the verified image")


def existing_release(api, candidate):
    tagged = check_tag(api, candidate)
    matches = [r for r in api.releases() if r["tag_name"] == candidate.tag]
    if not matches:
        return 0, "", bool(tagged)
    if len(matches) != 1:
        raise ValueError(f"Multiple releases for {candidate.tag}")
    release = matches[0]
    if release["draft"]:
        return release["id"], "", bool(tagged)
    # Never discard an older release that used a different packaging format.
    body = release.get("body") or ""
    name = image_name(candidate.version, candidate.nightly)
    checksum = re.search(rf"'([0-9a-f]{{64}})  {re.escape(name)}'", body)
    if not tagged or f"Source commit `{candidate.sha}`" not in body or not checksum:
        raise ValueError(f"{candidate.tag} is already published outside this process")
    files = list(api.assets(release["id"]))
    if len(files) > 1 or (files and files[0]["name"] != name):
        raise ValueError(f"{candidate.tag} has unrelated assets")
    if files and verified(api, files[0], name, checksum[1]):
        if candidate.nightly and release["prerelease"]:
            return release["id"], release["html_url"], True
        raise ValueError(f"{candidate.tag} is already published")
    return release["id"], "", True


def inspect(mode, sha, tag):
    if mode == "publish" and not tag:
        raise ValueError("Set TAG=vX.Y.Z, TAG=vX.Y.Z-rc.N or TAG=nightly")
    candidate = select(sha, tag or None)
    repository, previous, url, tagged = "", 0, "", False
    if mode == "publish":
        origin = git("remote", "get-url", "origin")
        match = re.fullmatch(r"(?:git@github\.com:|https://github\.com/|ssh://git@github\.com/)([^/]+/[^/]+)", origin)
        if not match:
            raise ValueError("Expected a github.com repository as origin")
        repository = match[1].removesuffix(".git")
        print(f"Target repository: {repository}", file=sys.stderr)
        api = GitHub(repository)
        api.check_commit(candidate.sha)
        previous, url, tagged = existing_release(api, candidate)
    return dict(asdict(candidate), repository=repository, previous=previous, url=url, tagged=tagged,
                nightly=candidate.nightly, prerelease=candidate.prerelease,
                image=image_name(candidate.version, candidate.nightly))


def check_step(step):
    details = json.loads(Path("release.json").read_text())
    candidate = Candidate(details["sha"], details["version"], details["tag"])
    api = GitHub(details["repository"])
    asset = verify_image(Path("source/dist"), candidate.version, candidate.nightly,
                         Path("checksum").read_text().strip())
    if step == "notes":
        body = generate(api, candidate, asset)
        previous, url, tagged = existing_release(api, candidate)
        if url or previous != details["previous"] or tagged != details["tagged"]:
            raise ValueError("The tag or release changed during the build. Run the task again")
        print(body, end="")
        return

    release_id = int(Path("draft-id").read_text())
    release = api.get(f"releases/{release_id}")
    tagged = check_tag(api, candidate)
    if (release["id"] != release_id or release["tag_name"] != candidate.tag
            or release["draft"] != (step != "published")
            or release["prerelease"] != candidate.prerelease
            or (release["body"] or "").splitlines() != Path("notes.md").read_text().splitlines()
            or (not tagged and (step != "uploaded" or release["target_commitish"] != candidate.sha))):
        raise ValueError("Release or tag changed during verification")
    check_upload(api, release_id, asset)
    if step == "published":
        print(release["html_url"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="step", required=True)
    metadata = commands.add_parser("inspect")
    metadata.add_argument("mode", choices=("build", "publish"))
    metadata.add_argument("sha")
    metadata.add_argument("tag")
    for step in ("notes", "uploaded", "draft", "published"):
        commands.add_parser(step)
    args = parser.parse_args()
    if args.step == "inspect":
        print(json.dumps(inspect(args.mode, args.sha, args.tag)))
    else:
        check_step(args.step)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, RuntimeError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"Release failed: {error}")
