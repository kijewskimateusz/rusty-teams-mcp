"""Generate notes for a reachable range of this fork, including changes outside PRs."""

import json
import re
import subprocess
import tomllib

from release_checks import ROOT, STABLE

FORK = "7210e57d4a73c4ba59b8cefe916f139445c51531"


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def previous_release(api, candidate):
    # Use remote tags. A local checkout might lack a tag or have a stale one.
    reachable = set(git("rev-list", f"{FORK}..{candidate.sha}").splitlines())
    published = [r for r in api.releases()
                 if not r["draft"] and r["published_at"] and r["tag_name"] != candidate.tag
                 and re.fullmatch("v" + STABLE, r["tag_name"])]
    for release in sorted(published, key=lambda r: r["published_at"], reverse=True):
        tag = release["tag_name"]
        revision = api.tag_sha(tag)
        if revision not in reachable:
            continue
        path = "crates/teams-mcp/Cargo.toml"
        if not git("ls-tree", "--name-only", revision, "--", path):
            continue
        package = tomllib.loads(git("show", f"{revision}:{path}"))["package"]
        if package["name"] == "teams-mcp":
            return tag, revision
    return None, FORK


def title(text):
    return re.sub(r"([\\`*_{}\[\]<>])", r"\\\1", " ".join(text.splitlines()))


def grouped_notes(pulls, repo):
    # JSON is a YAML subset. Read the same categories as GitHub without a YAML dependency.
    changelog = json.loads((ROOT / ".github/release.yml").read_text())["changelog"]
    remaining = dict(pulls)
    sections = []
    for group in changelog["categories"]:
        labels = set(group["labels"])
        entries = []
        for number, pull in list(remaining.items()):
            if "*" in labels or labels.intersection(item["name"] for item in pull["labels"]):
                entries.append(f"- {title(pull['title'])} ([#{number}]({repo}/pull/{number}))")
                del remaining[number]
        if entries:
            sections.append("## " + group["title"] + "\n\n" + "\n".join(entries))
    if remaining:
        raise ValueError("Missing catch-all category in .github/release.yml")
    return "\n\n".join(sections)


def generate(api, candidate, asset):
    previous, base = previous_release(api, candidate)
    sha = candidate.sha
    repo = f"https://github.com/{api.repository}"
    pulls = {}
    direct = []
    for line in git("log", "--reverse", "--format=%H%x00%s", f"{base}..{sha}").splitlines():
        commit, subject = line.split("\0", 1)
        merged = [pr for pr in api.pulls(commit) if pr["merged_at"]
                  and pr["base"]["repo"]["full_name"] == api.repository]
        if not merged:
            direct.append(f"- {title(subject)} ([{commit[:10]}]({repo}/commit/{commit}))")
        for pr in merged:
            pulls[pr["number"]] = pr

    changes = grouped_notes(pulls, repo)
    if direct:
        changes += "\n\n## Changes outside pull requests\n\n" + "\n".join(direct)
    start = previous or "the fork"
    if not changes.strip():
        changes = f"No changes since {start}."
    return (ROOT / ".github/release-notes.md").read_text().format(
        tag=candidate.tag, version=candidate.version, changes=changes.strip(), start=start,
        base=base, repo=repo, sha=sha, image=asset.name, digest=asset.digest,
        app="Teams MCP Nightly.app" if candidate.nightly else "Teams MCP.app",
        profile=("Nightly uses a separate sign-in, permissions and HTTP port (40616)."
                 if candidate.nightly else "The default HTTP port is 40615."),
    )
