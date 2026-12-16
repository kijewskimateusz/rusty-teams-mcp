"""GitHub.com REST calls used to prepare a draft. No publish, tag or delete operations."""

import hashlib
import json
import re
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import Request, urlopen


class GitHub:
    def __init__(self, repository, token):
        if not re.fullmatch(r"[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+", repository) or not token:
            raise ValueError("Missing GitHub repository or token")
        self.repository = repository
        self.token = token

    def _request(self, path, *, method="GET", body=None, upload=None, download=False):
        host = "api.github.com" if upload is None else "uploads.github.com"
        data = None
        headers = {
            "Accept": "application/octet-stream" if download else "application/vnd.github+json",
            "X-GitHub-Api-Version": "2026-03-10",
        }
        if upload is not None:
            data = upload.path.read_bytes()
            if hashlib.sha256(data).hexdigest() != upload.digest:
                raise ValueError(f"{upload.name} changed before upload")
            headers["Content-Type"] = "application/gzip" if upload.name.endswith(".gz") else "text/plain"
        elif body is not None:
            headers["Content-Type"] = "application/json"
            data = json.dumps(body).encode()
        request = Request(f"https://{host}/repos/{self.repository}/{path}", data, headers, method=method)
        # Release downloads may redirect to a signed URL on another host.
        request.add_unredirected_header("Authorization", f"Bearer {self.token}")
        with urlopen(request, timeout=90) as response:
            if download:
                return hashlib.file_digest(response, "sha256").hexdigest()
            return json.load(response)

    def _pages(self, path):
        page = 1
        while True:
            items = self._request(f"{path}?per_page=100&page={page}")
            if not isinstance(items, list):
                raise ValueError(f"Expected a list from {path}")
            yield from items
            if len(items) < 100:
                return
            page += 1

    def releases(self):
        return list(self._pages("releases"))

    def tag_exists(self, tag):
        try:
            self._request(f"git/ref/tags/{tag}")
        except HTTPError as error:
            error.close()
            if error.code == 404:
                return False
            raise
        return True

    def pulls(self, commit):
        return self._pages(f"commits/{commit}/pulls")

    def generate_notes(self, tag, sha, previous):
        result = self._request("releases/generate-notes", method="POST", body={
            "tag_name": tag, "target_commitish": sha, "previous_tag_name": previous,
            "configuration_file_path": ".github/release.yml",
        })
        if not result["body"].strip():
            raise ValueError("GitHub generated empty release notes")
        return result["body"]

    def create_draft(self, tag, sha, name, body):
        prerelease = "-rc." in tag
        fields = {
            "tag_name": tag, "target_commitish": sha, "name": name, "body": body,
            "prerelease": prerelease, "draft": True,
        }
        if prerelease:
            fields["make_latest"] = "false"
        return self._request("releases", method="POST", body=fields)

    def release(self, release_id):
        return self._request(f"releases/{release_id}")

    def rename(self, release_id, name):
        return self._request(f"releases/{release_id}", method="PATCH", body={"name": name})

    def assets(self, release_id):
        return self._pages(f"releases/{release_id}/assets")

    def upload(self, release_id, asset):
        query = urlencode({"name": asset.name})
        self._request(f"releases/{release_id}/assets?{query}", method="POST", upload=asset)

    def download_digest(self, asset_id):
        return self._request(f"releases/assets/{asset_id}", download=True)
