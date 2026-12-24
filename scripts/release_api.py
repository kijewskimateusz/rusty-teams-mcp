"""Read release metadata through the same GitHub CLI that Task uses for writes."""

import hashlib
import json
import re
import subprocess


class GitHub:
    def __init__(self, repository):
        if not re.fullmatch(r"[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+", repository):
            raise ValueError("Invalid GitHub repository")
        self.repository = repository

    def request(self, path, *flags):
        return subprocess.check_output([
            "gh", "api", "--hostname", "github.com", f"repos/{self.repository}/{path}", *flags,
        ])

    def get(self, path):
        return json.loads(self.request(path))

    def pages(self, path):
        pages = json.loads(self.request(path, "--paginate", "--slurp"))
        if not pages or not all(isinstance(page, list) for page in pages):
            raise ValueError(f"Expected a list from {path}")
        return [item for page in pages for item in page]

    def releases(self):
        return self.pages("releases")

    def check_commit(self, sha):
        if self.get(f"commits/{sha}")["sha"] != sha:
            raise ValueError(f"{sha} is not available in {self.repository}")

    def tag_sha(self, tag):
        # A missing ref gives an empty list. Permission failures still stop Task.
        refs = self.pages(f"git/matching-refs/tags/{tag}")
        exact = [ref for ref in refs if ref["ref"] == f"refs/tags/{tag}"]
        if not exact:
            return None
        obj = exact[0]["object"]
        while obj["type"] == "tag":
            obj = self.get(f"git/tags/{obj['sha']}")["object"]
        if obj["type"] != "commit":
            raise ValueError(f"{tag} does not identify a commit")
        return obj["sha"]

    def pulls(self, commit):
        return self.pages(f"commits/{commit}/pulls")

    def assets(self, release_id):
        return self.pages(f"releases/{release_id}/assets")

    def download_digest(self, asset_id):
        data = self.request(f"releases/assets/{asset_id}", "-H", "Accept: application/octet-stream")
        return hashlib.sha256(data).hexdigest()
