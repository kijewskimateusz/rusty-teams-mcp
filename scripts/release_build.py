"""Read the release version and date from the commit selected by Task."""

from dataclasses import dataclass
import tomllib

from release_checks import check_version
from release_notes import git


@dataclass(frozen=True)
class Candidate:
    sha: str
    version: str
    tag: str

    @property
    def nightly(self):
        return self.tag.startswith("nightly-")

    @property
    def prerelease(self):
        return self.nightly or self.version.startswith("0.") or "-rc." in self.version


def select(sha, tag):
    version = tomllib.loads(git("show", f"{sha}:Cargo.toml"))["workspace"]["package"]["version"]
    check_version(version)
    if tag == "nightly":
        day = git("show", "-s", "--format=%cs", sha).replace("-", "")
        tag = f"nightly-{day}-{sha[:7]}"
    elif tag is None:
        tag = "v" + version
    elif tag != "v" + version:
        raise ValueError(f"{sha} has Cargo version {version}. Expected v{version} or nightly")
    return Candidate(sha, version, tag)
