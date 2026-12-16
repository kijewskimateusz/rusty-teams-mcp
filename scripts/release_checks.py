"""Version and byte-level checks shared by the macOS builder and draft job."""

from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TARGET = "aarch64-apple-darwin"
WORKSPACE = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
VERSION = WORKSPACE["package"]["version"]
NUMBER = r"(?:0|[1-9][0-9]*)"
STABLE = rf"{NUMBER}\.{NUMBER}\.{NUMBER}"


def check_version(version):
    if not re.fullmatch(rf"{STABLE}(?:-rc\.{NUMBER})?", version):
        raise ValueError("Confirm the version as X.Y.Z or X.Y.Z-rc.N without a v prefix")
    if version != VERSION:
        raise ValueError(f"Expected workspace version {VERSION}, got {version}")


def check_cargo(version):
    check_version(version)
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"], cwd=ROOT,
    ))
    versions = [item["version"] for item in metadata["packages"] if item["name"] == "teams-mcp"]
    if versions != [version]:
        raise ValueError("The teams-mcp package version differs from the requested version")


def archive_name(version):
    return f"teams-mcp-{version}-{TARGET}.tar.gz"


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


@dataclass(frozen=True)
class Asset:
    path: Path
    size: int
    digest: str

    @property
    def name(self):
        return self.path.name


def verify_assets(directory, version, expected_digest):
    check_version(version)
    archive = directory / archive_name(version)
    checksum = directory / (archive.name + ".sha256")
    if directory.is_symlink() or set(directory.iterdir()) != {archive, checksum}:
        raise ValueError("Expected exactly the archive and its checksum in the artifact")
    for path in (archive, checksum):
        if path.is_symlink() or not path.is_file() or path.stat().st_size == 0:
            raise ValueError(f"Expected a non-empty regular file for {path.name}")
    digest = sha256(archive)
    if digest != expected_digest:
        raise ValueError("Archive differs from the one tested by the build job")
    if checksum.read_bytes() != f"{digest}  {archive.name}\n".encode("ascii"):
        raise ValueError("Invalid archive checksum file")
    return (Asset(archive, archive.stat().st_size, digest),
            Asset(checksum, checksum.stat().st_size, sha256(checksum)))
