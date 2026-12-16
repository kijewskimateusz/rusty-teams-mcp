"""Stage server sources or verify an Apple Silicon release (Python 3.11+)."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
BINARY = "teams-mcp"
TARGET = "aarch64-apple-darwin"
WORKSPACE = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
VERSION = WORKSPACE["package"]["version"]


def stage(destination):
    """Test the Cargo workspace without any desktop, vendor or local build files."""
    destination.mkdir(parents=True, exist_ok=False)
    for name in ("Cargo.toml", "Cargo.lock", "LICENSE"):
        shutil.copyfile(ROOT / name, destination / name)
    for member in WORKSPACE["members"]:
        path = Path(member)
        if path.parent != Path("crates") or not (ROOT / path / "Cargo.toml").is_file():
            raise ValueError(f"Expected an explicit workspace member in crates/, got {member}")
        target = destination / path
        target.mkdir(parents=True)
        shutil.copyfile(ROOT / path / "Cargo.toml", target / "Cargo.toml")
        if (ROOT / path / "build.rs").is_file():
            shutil.copyfile(ROOT / path / "build.rs", target / "build.rs")
        for name in ("src", "tests", "assets"):
            folder = ROOT / path / name
            if folder.exists():
                shutil.copytree(folder, target / name)


def smoke(binary, home, args, expected):
    def request(method, params, number=None):
        data = {"jsonrpc": "2.0", "method": method, "params": params}
        if number is not None:
            data["id"] = number
        return json.dumps(data) + "\n"

    wire = request("initialize", {
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": {"name": "release-check", "version": "1"},
    }, 1)
    wire += request("notifications/initialized", {})
    wire += request("tools/list", {}, 2)
    result = subprocess.run(
        [binary, "stdio", *args], input=wire, text=True, capture_output=True,
        cwd=binary.parent, timeout=30, check=True,
        env={**os.environ, "TEAMS_MCP_HOME": str(home)},
    )
    messages = [json.loads(line) for line in result.stdout.splitlines()]
    replies = {item["id"]: item["result"] for item in messages if "id" in item}
    info = replies[1]["serverInfo"]
    names = {tool["name"] for tool in replies[2]["tools"]}
    if info["name"] != "teams-mcp" or info["version"] != VERSION or names != expected:
        raise RuntimeError("Unexpected server identity or tool list")
    if result.stderr or (home / "p-smoke.browser").exists():
        raise RuntimeError("Unexpected diagnostic or browser launch during local discovery")


def check_host():
    if sys.platform != "darwin" or platform.machine() != "arm64":
        raise RuntimeError("Packaging requires native macOS on Apple Silicon")
    rust = subprocess.check_output(["rustc", "-vV"], text=True)
    if f"host: {TARGET}" not in rust.splitlines():
        raise RuntimeError(f"Packaging requires the native {TARGET} Rust toolchain")


def check_binary(binary):
    """Verify the extracted executable before running it, including on Rosetta-capable Macs."""
    archs = subprocess.check_output(["lipo", "-archs", binary], text=True).split()
    if archs != ["arm64"]:
        raise RuntimeError(f"Expected an arm64-only Mach-O executable, got {archs}")
    linked = subprocess.check_output(["otool", "-L", binary], text=True)
    for line in linked.splitlines()[1:]:
        library = line.strip().split(" (compatibility version", 1)[0]
        if not library.startswith(("/usr/lib/", "/System/Library/")):
            raise RuntimeError(f"Unbundled macOS dependency: {library}")


def package(output):
    """Package the host build only. Smoke-test the extracted copy before publishing."""
    check_host()
    name = f"teams-mcp-{VERSION}-{TARGET}"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp)
        staging = work / name
        staging.mkdir()
        target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        shutil.copy2(target / "release" / BINARY, staging)
        shutil.copyfile(ROOT / "LICENSE", staging / "LICENSE")
        guide = (ROOT / "crates/teams-mcp/README.md").read_text(encoding="utf-8")
        # Keep the installed guide self-contained, without source-tree links.
        guide, _, _ = guide.partition("\n## Test locally\n")
        (staging / "README.md").write_text(guide, encoding="utf-8")
        archive = Path(shutil.make_archive(str(work / name), "gztar", work, name))
        unpacked = work / "unpacked"
        shutil.unpack_archive(archive, unpacked)
        binary = unpacked / name / BINARY
        check_binary(binary)
        home = work / "profile"
        smoke(binary, home, ["--demo"], {
            "list_chats", "list_channels", "read_messages", "recent_messages",
            "search_messages", "get_image",
        })
        smoke(binary, home, ["--profile", "smoke"], {"session_status", "get_me"})
        with archive.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        shutil.copyfile(archive, output / archive.name)
        (output / (archive.name + ".sha256")).write_text(
            f"{digest}  {archive.name}\n", encoding="ascii", newline="\n",
        )
        print(f"Verified {output / archive.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=Path, help="copy only server sources to a new directory")
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    options = parser.parse_args()
    if options.stage:
        stage(options.stage)
    else:
        package(options.output)
