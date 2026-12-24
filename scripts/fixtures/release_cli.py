#!/usr/bin/env python3
"""Stand-ins for the native build and GitHub CLI in the Taskfile integration tests."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tomllib

state = Path(os.environ["FIXTURE_STATE"])
data = json.loads(state.read_text())
failure = data.get("failure")
args = sys.argv[1:]


def option(key):
    return args[args.index(key) + 1]


def native():
    assert not {"GH_TOKEN", "GITHUB_TOKEN", "TEAMS_MCP_HOME", "TEAMS_MCP_LINUX_TESTS"} & os.environ.keys()
    if Path(sys.argv[0]).name == "cargo":
        assert args[0] == "fetch" and "--locked" in args
        return
    assert "test" in args and args.index("test") < args.index("package")
    source = Path(option("--dir"))
    assert not (source / "untracked").exists()
    assert not (source / ".git").exists()
    assert Path(os.environ["CARGO_TARGET_DIR"]) == source.parent / "target"
    assert os.environ["CARGO_NET_OFFLINE"] == "true"
    version = tomllib.loads((source / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    data["builds"].append(version)
    if failure == "build":
        sys.exit("native tests failed")
    if failure == "move":
        subprocess.run(["git", "branch", "-f", "feature", "HEAD"], check=True)
    prefix = "Teams-MCP-Nightly" if "TAG=nightly" in args else "Teams-MCP"
    image = source / "dist" / f"{prefix}-{version}-macOS-arm64.dmg"
    image.parent.mkdir()
    content = f"synthetic DMG {len(data['builds'])}".encode()
    image.write_bytes(content)
    checksum = next(arg.split("=", 1)[1] for arg in args if arg.startswith("CHECKSUM="))
    Path(checksum).write_text(hashlib.sha256(content).hexdigest())
    if failure == "changed":
        image.write_bytes(b"modified")


def github():
    assert args[0] == "api"
    assert os.environ["GH_TOKEN"] == "synthetic"
    endpoint = next(a for a in args if a.startswith(("repos/", "https://")))
    upload = endpoint.startswith("https://uploads.github.com/")
    if not upload:
        assert option("--hostname") == "github.com"
    path = endpoint.removeprefix("https://uploads.github.com/").removeprefix("repos/demo/server/")
    method = option("-X") if "-X" in args else "GET"
    tag = data.get("tag")
    release = data.get("release")
    assets = data["assets"]
    if method == "GET":
        if path.startswith("git/matching-refs/tags/"):
            if failure == "permission":
                sys.exit("forbidden")
            return [{"ref": "refs/tags/" + tag, "object": {"type": "commit", "sha": data["sha"]}}] if tag else []
        if path.startswith("commits/"):
            if path.endswith("/pulls"):
                if failure == "notes":
                    sys.exit("history unavailable")
                return []
            if failure == "missing-commit":
                sys.exit("commit not found")
            return {"sha": path.split("/")[1]}
        if path == "releases":
            return [release] if release else []
        if release and path == f"releases/{release['id']}":
            return release
        if release and path == f"releases/{release['id']}/assets":
            return assets
        if path == "releases/assets/10":
            assert option("-H") == "Accept: application/octet-stream"
            return data["content"].encode()
        raise AssertionError(path)

    data["writes"].append(method + " " + path.split("?")[0])
    fields = {}
    for i, flag in enumerate(args):
        if flag in ("-F", "-f"):
            key, value = args[i + 1].split("=", 1)
            if flag == "-F":
                value = Path(value[1:]).read_text() if value.startswith("@") else json.loads(value)
            fields[key] = value
    if method == "POST" and path == "releases":
        assert not release and fields["draft"] and option("--jq") == ".id"
        data["id"] += 1
        data["release"] = dict(fields, id=data["id"], html_url=f"https://example.invalid/{data['id']}")
        return data["id"]
    assert release
    if method == "DELETE":
        assert path == f"releases/{release['id']}"
        del data["release"]
        assets.clear()
    elif upload:
        assert method == "POST" and release["draft"]
        assert option("-H") == "Content-Type: application/x-apple-diskimage"
        image = Path(option("--input"))
        assert path == f"releases/{release['id']}/assets?name={image.name}"
        if failure == "interrupt":
            sys.exit("upload interrupted")
        asset = dict(id=10, name=image.name, size=image.stat().st_size, state="uploaded",
                     digest="sha256:" + hashlib.sha256(image.read_bytes()).hexdigest())
        if failure == "no_digest":
            data["content"] = image.read_text()
            del asset["digest"]
        if failure in asset:
            asset[failure] = "incorrect"
        if failure != "missing":
            assets.append(asset)
        if failure == "extra":
            assets.append(asset)
        if failure == "race":
            data.update(tag=release["tag_name"], sha="b" * 40)
    elif method == "POST" and path == "git/refs":
        assert not tag and fields["ref"] == "refs/tags/" + release["tag_name"]
        data.update(tag=release["tag_name"], sha=fields["sha"])
        if failure == "tag_moved":
            data["sha"] = "b" * 40
        if failure == "asset_removed":
            assets.clear()
        if failure == "notes_edited":
            release["body"] = "another release"
    elif method == "PATCH":
        assert path == f"releases/{release['id']}"
        assert tag == release["tag_name"] and data["sha"] == release["target_commitish"]
        assert fields["make_latest"] == ("false" if release["prerelease"] else "true")
        assert fields["draft"] is False
        release.update(fields)
        release["published_at"] = "2026-01-01"
        if failure == "lost response":
            sys.exit("lost response")
    else:
        raise AssertionError(args)


try:
    if Path(sys.argv[0]).name == "gh":
        result = github()
        if isinstance(result, list):
            assert "--paginate" in args and "--slurp" in args
            result = [result]
        if isinstance(result, bytes):
            sys.stdout.buffer.write(result)
        elif result is not None:
            print(json.dumps(result))
    else:
        native()
finally:
    state.write_text(json.dumps(data))
