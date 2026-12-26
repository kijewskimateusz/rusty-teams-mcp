"""Stage server sources or verify an Apple Silicon disk image (Python 3.11+)."""

import argparse
import json
import os
from pathlib import Path
import platform
import plistlib
import select
import shutil
import subprocess
import sys
import tempfile

from release_checks import (ROOT, TARGET, workspace, check_cargo, image_name,
                            sha256, verify_image)

BINARY = "teams-mcp"
MINIMUM_OS = "14.0"


def menu_info(app, version, nightly):
    return {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": ["en"],
        "CFBundleIdentifier": "com.github.kijewskimateusz.teams-mcp" + (".nightly" if nightly else ""),
        "CFBundleName": app.stem,
        "CFBundleExecutable": "TeamsMCPMenu",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version.split("-")[0],
        "CFBundleVersion": version.replace("-rc.", "b"),
        "LSMinimumSystemVersion": MINIMUM_OS,
        "LSUIElement": True,
        "NSHighResolutionCapable": True,
    }


def write_resources(app, root, version, nightly):
    contents = app / "Contents"
    (contents / "Info.plist").write_bytes(plistlib.dumps(menu_info(app, version, nightly)))
    resources = contents / "Resources"
    resources.mkdir()
    shutil.copyfile(root / "LICENSE", resources / "LICENSE")
    guide = (root / "crates/teams-mcp/README.md").read_text(encoding="utf-8")
    (resources / "README.md").write_text(guide.partition("\n## Test locally\n")[0], encoding="utf-8")


def check_menu(app, binary, info, home):
    contents = app / "Contents"
    helper = contents / "MacOS" / BINARY
    check_binary(contents / "MacOS/TeamsMCPMenu")
    check_binary(helper)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    if plistlib.loads((contents / "Info.plist").read_bytes()) != info:
        raise RuntimeError("Unexpected app metadata")
    if sha256(helper) != sha256(binary):
        raise RuntimeError("The bundled helper differs from the release build")
    snapshot = subprocess.run(
        [helper, "menu-status"], text=True, capture_output=True, timeout=10, check=True,
        env={**os.environ, "TEAMS_MCP_HOME": str(home)},
    )
    expected = {"server": "inactive", "state": "login_required"}
    if snapshot.stderr or json.loads(snapshot.stdout) != expected or home.exists():
        raise RuntimeError("Menu status must leave an empty installation untouched")
    return helper


def stage(destination):
    """Test the Cargo workspace without any desktop, vendor or local build files."""
    destination.mkdir(parents=True, exist_ok=False)
    for name in ("Cargo.toml", "Cargo.lock", "LICENSE"):
        shutil.copyfile(ROOT / name, destination / name)
    for member in workspace(ROOT)["members"]:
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


def check_denied(helper, env, args):
    result = subprocess.run([helper, *args], env=env, text=True, capture_output=True, timeout=10)
    if result.returncode != 1 or result.stdout or result.stderr != "teams-mcp: login_required\n":
        raise RuntimeError(f"Expected Teams verification before {args[0]}")


def check_owner(helper, home):
    """Check the private helper in the installed app without opening a browser."""
    env = {**os.environ, "TEAMS_MCP_HOME": str(home)}
    with subprocess.Popen([helper, "menu-setup"], env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as owner:
        try:
            if not select.select([owner.stderr], [], [], 10)[0] or os.read(owner.stderr.fileno(), 6) != b"ready\n":
                raise RuntimeError("The menu helper did not start")
            snapshot = subprocess.run([helper, "menu-status"], env=env, text=True,
                                      capture_output=True, check=True, timeout=10)
            status = json.loads(snapshot.stdout)
            if (snapshot.stderr or status.get("state") != "login_required" or
                    status.get("server") != "active" or status.get("owner_only") is not True):
                raise RuntimeError("Unexpected status before verification")
            check_denied(helper, env, ["menu-http", "--port", "40615"])
            check_denied(helper, env, ["menu-token"])
            stdout, stderr = owner.communicate(timeout=10)
            if owner.returncode or stdout or stderr:
                raise RuntimeError("Menu helper did not shut down cleanly")
        finally:
            if owner.poll() is None:
                owner.kill()
    if any(home.glob("*.browser")) or any(home.glob("*.http.json")) or any(home.glob("*.sock")):
        raise RuntimeError("Unexpected browser, credentials or socket after shutdown")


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


def check_cli(binary, version):
    output = subprocess.check_output([binary, "--version"], text=True, timeout=30)
    if output.strip() != f"{BINARY} {version}":
        raise RuntimeError("Unexpected teams-mcp --version in the application")


def check_channel(helper, home, nightly):
    """Catch a numbered app containing a nightly server or vice versa."""
    data = home / "Library/Application Support"
    data.mkdir(parents=True)
    env = {**os.environ, "HOME": str(home)}
    env.pop("TEAMS_MCP_HOME", None)
    # EOF closes the menu owner immediately. No sign-in or token is needed.
    subprocess.run([helper, "menu-setup"], env=env, stdin=subprocess.DEVNULL, check=True, timeout=10)
    profile = data / ("RustyTeamsMcpNightly" if nightly else "RustyTeamsMcp")
    if not (profile / "p-work.lock").is_file() or (profile / "p-work.http.json").exists():
        raise RuntimeError("Bundled helper does not match the selected installation")


def copy_from_image(image, name, work):
    mount = work / "mount"
    mount.mkdir()
    subprocess.run(["hdiutil", "attach", "-readonly", "-nobrowse", "-quiet",
                    "-mountpoint", mount, image], check=True)
    try:
        if (mount / "Applications").readlink() != Path("/Applications"):
            raise RuntimeError("Missing Applications shortcut")
        installed = work / name
        subprocess.run(["codesign", "--verify", "--deep", "--strict", mount / name], check=True)
        subprocess.run(["ditto", mount / name, installed], check=True)
        return installed
    finally:
        subprocess.run(["hdiutil", "detach", "-quiet", mount], check=True)


def verify_package(images, work, root, version, nightly):
    """Run the helper from a copy of the signed app on the finished DMG."""
    binary = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")) / "release" / BINARY
    name = "Teams MCP Nightly.app" if nightly else "Teams MCP.app"
    image = images / image_name(version, nightly)
    digest = sha256(image)
    installed = copy_from_image(image, name, work)
    helper = check_menu(installed, binary, menu_info(installed, version, nightly), work / "empty")
    check_cli(helper, version)
    check_channel(helper, work / "user", nightly)
    check_owner(helper, work / "data")
    return verify_image(images, version, nightly, digest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--stage", type=Path, help="copy only server sources to a new directory")
    action.add_argument("--check-host", action="store_true")
    action.add_argument("--image-name", action="store_true")
    action.add_argument("--resources", type=Path, metavar="APP")
    action.add_argument("--verify", type=Path, metavar="WORK")
    parser.add_argument("--checksum", type=Path)
    parser.add_argument("--nightly", action="store_true")
    options = parser.parse_args()
    if options.stage:
        stage(options.stage)
        return
    check_host()
    if options.check_host:
        return
    root = Path.cwd()
    version = workspace(root)["package"]["version"]
    if options.image_name:
        print(image_name(version, options.nightly))
    elif options.resources:
        check_cargo(version, root)
        write_resources(options.resources, root, version, options.nightly)
    else:
        # ditto preserves read-only directories from the mounted image.
        with tempfile.TemporaryDirectory(dir=options.verify) as temp:
            asset = verify_package(options.verify / "images", Path(temp), root, version, options.nightly)
        if options.checksum:
            options.checksum.write_text(asset.digest)
        print(f"Verified on Apple Silicon: {asset.name}")
        print(f"SHA-256: {asset.digest}")


if __name__ == "__main__":
    main()
