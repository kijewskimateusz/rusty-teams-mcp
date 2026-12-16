"""Stage server sources or verify an Apple Silicon release (Python 3.11+)."""

import argparse
import gzip
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import sys
import tarfile
import tempfile

from release_checks import ROOT, TARGET, VERSION, WORKSPACE, archive_name, check_cargo, sha256, verify_assets

BINARY = "teams-mcp"
APP = Path("Teams MCP.app")
MENU = APP / "Contents/MacOS/TeamsMCPMenu"
HELPER = MENU.with_name(BINARY)
MINIMUM_OS = "14.0"


def build_menu(staging, version):
    executable = staging / MENU
    executable.parent.mkdir(parents=True)
    sources = sorted((ROOT / "macos").glob("*.swift"))
    subprocess.run([
        "xcrun", "swiftc", "-O", "-parse-as-library", "-target", f"arm64-apple-macosx{MINIMUM_OS}",
        *sources, "-o", executable,
    ], check=True)
    info = {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": ["en"],
        "CFBundleIdentifier": "com.github.kijewskimateusz.teams-mcp",
        "CFBundleName": "Teams MCP",
        "CFBundleExecutable": MENU.name,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version.split("-")[0],
        "CFBundleVersion": version.replace("-rc.", "b"),
        "LSMinimumSystemVersion": MINIMUM_OS,
        "LSUIElement": True,
        "NSHighResolutionCapable": True,
    }
    (staging / APP / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    shutil.copyfile(staging / BINARY, staging / HELPER)
    (staging / HELPER).chmod(0o755)
    subprocess.run(["codesign", "--force", "--sign", "-", "--timestamp=none", staging / APP], check=True)


def check_menu(folder, home):
    check_binary(folder / MENU)
    check_binary(folder / HELPER)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", folder / APP], check=True)
    if sha256(folder / HELPER) != sha256(folder / BINARY):
        raise RuntimeError("The menu helper must match the standalone server")
    snapshot = subprocess.run(
        [folder / HELPER, "status"], text=True, capture_output=True, timeout=10, check=True,
        env={**os.environ, "TEAMS_MCP_HOME": str(home)},
    )
    expected = {"server": "inactive", "state": "login_required"}
    if snapshot.stderr or json.loads(snapshot.stdout) != expected or home.exists():
        raise RuntimeError("Menu status must leave an empty installation untouched")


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
    if result.stderr or any(home.glob("*.browser")):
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


def create_archive(work, staging, version):
    # A retry with the same files must produce the same bytes across runner users and clocks.
    archive = work / archive_name(version)
    with archive.open("wb") as stream, gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as tar:
            for name in (MENU, HELPER, APP / "Contents/Info.plist", APP / "Contents/_CodeSignature/CodeResources",
                         "LICENSE", "README.md"):
                source = staging / name
                entry = tarfile.TarInfo(f"{staging.name}/{name}")
                entry.mode = 0o755 if name in (MENU, HELPER) else 0o644
                entry.size = source.stat().st_size
                with source.open("rb") as data:
                    tar.addfile(entry, data)
            # Keep the standalone CLI movable without storing a second copy in the download.
            cli = tarfile.TarInfo(f"{staging.name}/{BINARY}")
            cli.type = tarfile.LNKTYPE
            cli.linkname = f"{staging.name}/{HELPER}"
            cli.mode = 0o755
            tar.addfile(cli)
    return archive


def check_cli(binary):
    version = subprocess.check_output([binary, "--version"], text=True, timeout=30)
    if version.strip() != f"{BINARY} {VERSION}":
        raise RuntimeError("Unexpected teams-mcp --version in the archive")


def package(output, expected_version=None):
    """Package the host build only. Smoke-test the extracted copy before publishing."""
    check_host()
    check_cargo(VERSION if expected_version is None else expected_version)
    name = archive_name(VERSION).removesuffix(".tar.gz")
    output.mkdir(parents=True, exist_ok=True)
    if expected_version is not None and (output.is_symlink() or any(output.iterdir())):
        raise ValueError("Release packaging requires a fresh output directory")
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp)
        staging = work / name
        staging.mkdir()
        target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        shutil.copy2(target / "release" / BINARY, staging)
        build_menu(staging, VERSION)
        shutil.copyfile(ROOT / "LICENSE", staging / "LICENSE")
        guide = (ROOT / "crates/teams-mcp/README.md").read_text(encoding="utf-8")
        # Keep the installed guide self-contained, without source-tree links.
        guide, _, _ = guide.partition("\n## Test locally\n")
        (staging / "README.md").write_text(guide, encoding="utf-8")
        archive = create_archive(work, staging, VERSION)
        unpacked = work / "unpacked"
        shutil.unpack_archive(archive, unpacked)
        binary = unpacked / name / BINARY
        check_binary(binary)
        check_menu(binary.parent, work / "empty")
        check_cli(binary)
        home = work / "data"
        smoke(binary, home, ["--demo"], {
            "list_chats", "list_channels", "read_messages", "recent_messages",
            "search_messages", "get_image",
        })
        if home.exists():
            raise RuntimeError("Demo mode must not create session data")
        smoke(binary, home, [], {"session_status", "get_me"})
        digest = sha256(archive)
        shutil.copyfile(archive, output / archive.name)
        (output / (archive.name + ".sha256")).write_text(
            f"{digest}  {archive.name}\n", encoding="ascii", newline="\n",
        )
        if expected_version is not None:
            verify_assets(output, expected_version, digest)
        print(f"Verified {output / archive.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", type=Path, help="copy only server sources to a new directory")
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    parser.add_argument("--expected-version", help="confirm the release version and require a clean output directory")
    options = parser.parse_args()
    if options.stage:
        stage(options.stage)
    else:
        package(options.output, options.expected_version)
