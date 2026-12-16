"""Generate notes for a reachable range of this fork, including changes outside PRs."""

import json
import re
import subprocess
import tomllib

from release_checks import ROOT, STABLE, archive_name

FORK = "7210e57d4a73c4ba59b8cefe916f139445c51531"


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def ancestor(base, sha):
    result = subprocess.run(["git", "merge-base", "--is-ancestor", base, sha], cwd=ROOT)
    if result.returncode not in (0, 1):
        result.check_returncode()
    return result.returncode == 0


def previous_release(releases, sha):
    if not ancestor(FORK, sha) or sha == FORK:
        raise ValueError("Selected commit must descend from the teams-mcp fork point")
    stable = [r for r in releases if not r["draft"] and not r["prerelease"]
              and r["published_at"] and re.fullmatch("v" + STABLE, r["tag_name"])]
    for release in sorted(stable, key=lambda r: r["published_at"], reverse=True):
        tag = release["tag_name"]
        revision = git("rev-parse", "--verify", f"refs/tags/{tag}^{{commit}}")
        if revision == FORK or not ancestor(FORK, revision) or not ancestor(revision, sha):
            continue
        path = "crates/teams-mcp/Cargo.toml"
        if not git("ls-tree", "--name-only", revision, "--", path):
            continue
        package = tomllib.loads(git("show", f"{revision}:{path}"))["package"]
        if package["name"] == "teams-mcp":
            return tag, revision
    if git("tag", "--list", "mcp-base"):
        if git("rev-parse", "refs/tags/mcp-base^{commit}") != FORK:
            raise ValueError("mcp-base does not identify the fork point")
        return "mcp-base", FORK
    return None, FORK


def title(text):
    return re.sub(r"([\\`*_{}\[\]<>])", r"\\\1", " ".join(text.splitlines()))


def first_notes(pulls, repo):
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


def generate(api, version, sha, previous, base):
    repo = f"https://github.com/{api.repository}"
    pulls = {}
    direct = []
    for line in git("log", "--reverse", "--format=%H%x00%s", f"{base}..{sha}").splitlines():
        commit, subject = line.split("\0", 1)
        merged = [pr for pr in api.pulls(commit) if pr["merged_at"]
                  and pr["base"]["ref"] == "main" and pr["base"]["repo"]["full_name"] == api.repository]
        if not merged:
            direct.append(f"- {title(subject)} ([{commit[:10]}]({repo}/commit/{commit}))")
        for pr in merged:
            pulls[pr["number"]] = pr

    if previous:
        changes = api.generate_notes("v" + version, sha, previous)
    else:
        changes = first_notes(pulls, repo)
    if direct:
        changes += "\n\n## Changes outside pull requests\n\n" + "\n".join(direct)
    if not changes.strip():
        raise ValueError("No changes to describe since the previous release")
    if not previous:
        changes += f"\n\n[All changes since the fork]({repo}/compare/{base}...{sha})"
    archive = archive_name(version)
    return (ROOT / ".github/release-notes.md").read_text().format(
        version=version, changes=changes.strip(), archive=archive,
        folder=archive.removesuffix(".tar.gz"), repo=repo, sha=sha,
    )
