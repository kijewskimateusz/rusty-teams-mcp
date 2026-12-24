"""Version and byte-level checks shared by packaging and local publication."""

from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TARGET = "aarch64-apple-darwin"


def workspace(root):
    return tomllib.loads((root / "Cargo.toml").read_text())["workspace"]


NUMBER = r"(?:0|[1-9][0-9]*)"
STABLE = rf"{NUMBER}\.{NUMBER}\.{NUMBER}"


def check_version(version):
    if not re.fullmatch(rf"{STABLE}(?:-rc\.{NUMBER})?", version):
        raise ValueError("Confirm the version as X.Y.Z or X.Y.Z-rc.N without a v prefix")


def check_cargo(version, root=ROOT):
    check_version(version)
    expected = workspace(root)["package"]["version"]
    if version != expected:
        raise ValueError(f"Expected workspace version {expected}, got {version}")
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"], cwd=root,
    ))
    versions = [item["version"] for item in metadata["packages"] if item["name"] == "teams-mcp"]
    if versions != [version]:
        raise ValueError("The teams-mcp package version differs from the requested version")


def image_name(version, nightly):
    check_version(version)
    prefix = "Teams-MCP-Nightly" if nightly else "Teams-MCP"
    return f"{prefix}-{version}-macOS-arm64.dmg"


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


def verify_image(directory, version, nightly, expected_digest):
    image = directory / image_name(version, nightly)
    if directory.is_symlink() or set(directory.iterdir()) != {image}:
        raise ValueError("Expected exactly one disk image for the selected version")
    if image.is_symlink() or not image.is_file() or image.stat().st_size == 0:
        raise ValueError("Expected a non-empty regular disk image")
    digest = sha256(image)
    if digest != expected_digest:
        raise ValueError("Disk image changed after verification")
    return Asset(image, image.stat().st_size, digest)
