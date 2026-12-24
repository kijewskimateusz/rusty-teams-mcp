"""Read-only validation of the current pull request description and changed paths."""

from http.client import HTTPException
import json
import os
import re
import sys
import urllib.request

IMAGE = re.compile(
    r'(?<!\\)!\[[^\]\n]*\]\(\s*(?:<[^<>]+>|(?P<path>(?:\\\S|[^\\<>\s])+))(?:\s+"[^"]*")?\s*\)'
    r"""|<img\b[^>]*?\ssrc\s*=\s*(?P<quote>["'])[^"'\s>]+(?P=quote)[^>]*>""",
    re.IGNORECASE,
)
NO_CHANGE = re.compile(r"[-*] +\[x\] +No visible change[\s:—–-].*\w", re.IGNORECASE)
VENDOR = re.compile(r"\bvendor\b(?:/\S*)?", re.IGNORECASE)


def balanced_path(path: str) -> bool:
    depth = 0
    for token in re.findall(r"\\.|[()]", path):
        if token == "(":
            depth += 1
        elif token == ")":
            if not depth:
                # The image ended before the rest of the line, e.g. two adjacent images.
                return True
            depth -= 1
    return depth == 0


def has_evidence(lines: list[str]) -> bool:
    if any(NO_CHANGE.match(line) for line in lines):
        return True
    content = re.sub(r"`+[^`]*`+", "", "\n".join(lines))
    for image in IMAGE.finditer(content):
        start = content.rfind("\n", 0, image.start()) + 1
        if not content.startswith(("    ", "\t"), start) and balanced_path(image["path"] or ""):
            return True
    return False


def visible_lines(body: str):
    fence = None
    in_comment = False
    for line in body.splitlines():
        if fence:
            if fence.fullmatch(line):
                fence = None
            continue
        if in_comment:
            _, end, line = line.partition("-->")
            if not end:
                continue
            in_comment = False
        if opening := re.match(r"( {0,3}(?:[-*+]|\d+[.)]) +)? {0,3}(`{3,}|~{3,})", line):
            indent = " " * len(opening[1] or "")
            marker = opening[2]
            fence = re.compile(indent + r" {0,3}" + marker + marker[0] + r"*[ \t]*")
            continue
        line = re.sub(r"<!--.*?-->", "", line)
        line, start, _ = line.partition("<!--")
        in_comment = bool(start)
        if line.strip():
            yield line


def sections(body: str) -> dict[str, list[str]]:
    result = {}
    content = []
    for line in visible_lines(body):
        if heading := re.fullmatch(r" {0,3}(#{1,2})[ \t]+(.+?)\s*", line):
            content = result.setdefault(heading[2].casefold(), []) if heading[1] == "##" else []
        else:
            content.append(line)
    return result


def check(body: str, paths: list[str]) -> list[str]:
    fields = sections(body)
    missing = []
    for name in ("Summary", "AI model", "Tests"):
        if not fields.get(name.casefold()):
            missing.append(f"**{name}** — fill in `## {name}`.")
    reviews = {
        entry[1].casefold()
        for line in fields.get("review", [])
        if (entry := re.fullmatch(r"(?:[-*+]|\d+[.)])\s+(\S.*?)\s*", line))
    }
    if len(reviews) < 2:
        missing.append(
            "**Review** — list two independent reviews as separate top-level bullets "
            "in `## Review`. Indent findings."
        )
    if any(re.fullmatch(r"macos/[^/]+\.swift", path) for path in paths):
        if not has_evidence(fields.get("screenshot", [])):
            missing.append(
                "**Screenshot** — embed a demo image in `## Screenshot` or write "
                "`- [x] No visible change` with a reason on the same line."
            )
    for folder in ("openspec/", ".specify/", ".kiro/"):
        if any(path.startswith(folder) for path in paths):
            missing.append(f"**Scope** — remove `{folder}` from the diff.")
    if any(path.startswith("vendor/") for path in paths):
        remainder, references = VENDOR.subn("", " ".join(fields.get("summary", [])))
        if not references or not re.search(r"\w", remainder):
            missing.append("**Scope** — explain why `vendor/` changed in `## Summary`.")
    return missing


def get_json(url: str):
    request = urllib.request.Request(url, headers={"Accept": "application/vnd.github+json"})
    if token := os.environ.get("GITHUB_TOKEN"):
        request.add_header("Authorization", f"Bearer {token}")
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)


class DiffError(Exception):
    """A fixed diagnostic safe for the public job summary."""


def changed_paths(url: str, count: int) -> list[str]:
    if type(count) is not int or count < 0:
        raise ValueError("Invalid file count")
    if count > 3000:
        raise DiffError("Split the diff to fit GitHub's 3,000-file API limit.")
    paths = []
    filenames = set()
    for offset in range(0, count, 100):
        page = get_json(f"{url}/files?per_page=100&page={offset // 100 + 1}")
        if not isinstance(page, list) or len(page) != min(100, count - offset):
            raise DiffError("The file list is incomplete. Check API access and retry.")
        for file in page:
            filename = file["filename"]
            if filename in filenames:
                raise DiffError("GitHub repeated a file. Retry against the latest revision.")
            filenames.add(filename)
            paths.append(filename)
            if file.get("status") == "renamed" or "previous_filename" in file:
                paths.append(file["previous_filename"])
    if not all(isinstance(path, str) and path for path in paths):
        raise ValueError("Invalid path")
    return paths


def validate(url: str, expected_head: str | None) -> list[str]:
    before = get_json(url)
    if expected_head and before["head"]["sha"] != expected_head:
        raise DiffError("The PR has new commits. Check the run for the latest revision.")
    paths = changed_paths(url, before["changed_files"])
    # Edits may arrive while paging through the diff. Use the latest body for this revision.
    current = get_json(url)
    if (before["changed_files"] != current["changed_files"]
            or any(before[side]["sha"] != current[side]["sha"] for side in ("base", "head"))):
        raise DiffError("The diff changed during validation. Check the run for the latest revision.")
    body = current["body"]
    return check("" if body is None else body, paths)


def main(args: list[str]) -> int:
    repository = os.environ.get("GITHUB_REPOSITORY", "kijewskimateusz/rusty-teams-mcp")
    if len(args) == 2 and args[0] == "--dry-run":
        number = args[1].removeprefix(f"https://github.com/{repository}/pull/").rstrip("/")
        expected_head = None
    elif not args:
        number = os.environ.get("PR_NUMBER", "")
        expected_head = os.environ.get("PR_HEAD_SHA")
    else:
        number = ""
    if not re.fullmatch(r"[1-9][0-9]*", number):
        print("Usage: python3 .github/scripts/pr_gate.py --dry-run <PR number or URL>")
        return 2
    try:
        missing = validate(f"https://api.github.com/repos/{repository}/pulls/{number}", expected_head)
    except (DiffError, HTTPException, OSError, ValueError, TypeError, KeyError) as error:
        print(f"## #{number} — could not validate the current PR\n")
        missing = [str(error) if isinstance(error, DiffError) else "Check GitHub API access and retry the file lookup."]
        status = 2
    else:
        if not missing:
            print(f"## #{number} — ready for review")
            return 0
        print(f"## #{number} — description needs work\n")
        status = 1
    for item in missing:
        print(f"- {item}")
        if not args and os.environ.get("GITHUB_ACTIONS") == "true":
            print(f"::error title=PR validation::{item}", file=sys.stderr)
    if status == 1:
        print("\nEdit the description or update the diff to refresh PR validation.")
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
