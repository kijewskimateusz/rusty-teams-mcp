"""Opt-in, read-only Teams Web checks. Never run this script in CI.

Use an approved test account. The disposable profile allows all chats and
channels. By default the query goes to Microsoft and events are scoped to
self notes. Use --collections for saved messages, pins and follow states only.
Only fixed labels, elapsed times and gap codes may reach the console.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time


GAPS = {
    "cursor_unavailable", "disconnected", "service_loss_before_ready",
    "service_message_loss", "observer_overflow", "decode_error", "journal_overflow",
}
ERRORS = {
    "access_denied", "capability_unavailable", "login_required", "login_timeout",
    "identity_mismatch", "identity_unverified", "browser_closed", "browser_unavailable",
    "browser_tab_unavailable",
    "offline", "rate_limited", "request_timeout", "not_found", "resync_required",
}


class CheckFailed(Exception):
    pass


def require(condition, label):
    if not condition:
        raise CheckFailed(label)


class Client:
    def __init__(self, process):
        self.process = process
        self.number = 0

    def rpc(self, method, params, notify=False):
        request = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notify:
            self.number += 1
            request["id"] = self.number
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        if notify:
            return
        timer = threading.Timer(150, self.process.kill)
        timer.start()
        try:
            for line in self.process.stdout:
                reply = json.loads(line)
                if reply.get("id") == self.number:
                    require("result" in reply, "MCP request failed")
                    return reply["result"]
            raise CheckFailed("MCP process stopped")
        finally:
            timer.cancel()

    def call(self, name, **args):
        reply = self.rpc("tools/call", {"name": name, "arguments": args})
        data = reply.get("structuredContent", {})
        if reply.get("isError"):
            code = data.get("code")
            raise CheckFailed(name + " failed " + (code if code in ERRORS else "unknown"))
        return data


def check_wait(client, cursor=None):
    args = {"conversation_id": "48:notes", "timeout_seconds": 7}
    if cursor:
        args["cursor"] = cursor
    result = client.call("wait_for_event", **args)
    reasons = result["resync_reasons"]
    require(set(reasons) <= GAPS, "Unknown gap reason")
    require(result["resync_required"] is bool(reasons) and
            result["partial"] is bool(reasons) and bool(result["refresh"]) == bool(reasons),
            "Inconsistent refresh advice")
    require(not cursor or "cursor_unavailable" in reasons, "Stale cursor accepted")
    require(result["timed_out"] is (result["event"] is None), "Unexpected wait result")
    require(client.call("session_status")["listening"] is False, "Listener still active")
    print("Resumed" if cursor else "Fresh", "timeout" if result["timed_out"] else "event",
          ", ".join(reasons) or "continuous", flush=True)
    require(bool(result["next_cursor"]), "Missing event cursor")
    return result["next_cursor"]


def search(client, mode, cursor=None):
    args = {"query": "test", "limit": 2, "mode": mode, "include_diagnostics": True}
    if cursor:
        args["cursor"] = cursor
    start = time.monotonic()
    result = client.call("search_messages", **args)
    elapsed = round(1000 * (time.monotonic() - start))
    require(result["source"] == mode and len(result["hits"]) <= 2, "Invalid search page")
    timings = result.get("diagnostics", {})
    require(cursor or timings, "Missing search timings")
    values = []
    for key in ("query_ms", "channels_ms", "chats_ms"):
        if timings:
            value = timings[key]
            require(type(value) is int and 0 <= value <= elapsed + 1, "Invalid duration")
            values.append(f"{key}={value}")
    print(mode, "continuation" if cursor else "first", f"total_ms={elapsed}", *values,
          "hits" if result["hits"] else "empty", flush=True)
    return result


def check_reads(client):
    require(client.call("session_status")["write"] is False, "Unexpected write grant")
    client.call("get_me")
    first = search(client, "server")
    search(client, "hybrid")
    if first["next_cursor"]:
        second = search(client, "server", first["next_cursor"])

        def keys(page):
            return {(row["conversation_id"], row.get("thread_root_id"), row["message_id"])
                    for row in page["hits"]}

        require(keys(first).isdisjoint(keys(second)), "Repeated search result")
    check_wait(client, check_wait(client))


def check_collections(client):
    status = client.call("session_status")
    require(status["saved_access"] and not status["write"], "Unexpected grants")
    saved = client.call("list_saved", limit=2)
    require(isinstance(saved["items"], list), "Invalid saved list")
    print("Saved list received", flush=True)

    def pins(item):
        result = client.call("list_pins", conversation_id=item["id"], limit=1)
        require(all(p["conversation_id"] == item["id"] for p in result["items"]),
                "Unexpected pin address")

    chats = client.call("list_chats", limit=10)["chats"]
    chat = next((c for c in chats if c["id"].startswith("19:")), None)
    if chat:
        pins(chat)
        print("Chat pins received", flush=True)
    else:
        print("Chat pins skipped, no eligible chat on page", flush=True)
    channels = client.call("list_channels", limit=10)["channels"]
    if not channels:
        print("Channel checks skipped, no channels on page", flush=True)
        return
    channels.sort(key=lambda c: c.get("membership_type") != "standard")
    pins(channels[0])
    print("Channel pins received", flush=True)
    for channel in channels[:4]:
        result = client.call("list_threads", conversation_id=channel["id"],
                             team_id=channel["team_id"], limit=1, include_follow_state=True)
        if result["items"]:
            require(result["items"][0].get("follow_state") in {
                "implicit_follow", "explicit_follow", "explicit_unfollow", "unset",
            }, "Missing follow state")
            print("Thread preference received", flush=True)
            return
    print("Thread check skipped, no post found", flush=True)


def run(binary, browser, home, collections=False):
    env = {**os.environ, "TEAMS_MCP_HOME": str(home)}
    profile = ["--profile", "probe"]

    def owner(action, *args):
        reply = subprocess.run([binary, action, *profile, *args], env=env, capture_output=True,
                               timeout=350 if action == "login" else 60)
        if reply.returncode:
            code = reply.stderr.decode(errors="ignore").strip().removeprefix("teams-mcp: ")
            raise CheckFailed(action + " failed " + (code if code in ERRORS else "unknown"))

    with subprocess.Popen([binary, "stdio", *profile], env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          encoding="utf-8") as process:
        client = Client(process)
        try:
            client.rpc("initialize", {
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "read-check", "version": "1"},
            })
            client.rpc("notifications/initialized", {}, notify=True)
            require(client.call("session_status")["state"] == "login_required", "Expected empty profile")
            print("Sign in to the test account in the Microsoft window.", flush=True)
            owner("login", "--allow-all-chats", "--allow-all-channels",
                  *(["--allow-saved"] if collections else []),
                  *(["--browser", browser] if browser else []))
            print("Signed in", flush=True)
            if collections:
                check_collections(client)
            else:
                check_reads(client)
        finally:
            try:
                owner("logout", "--confirm")
                if process.poll() is None:
                    require(client.call("session_status")["state"] == "login_required", "Logout failed")
            finally:
                process.stdin.close()
                try:
                    process.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            require(all(p.name == "p-probe.lock" for p in home.iterdir()), "Profile data remained")
            print("Local profile removed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", action="store_true", required=True,
                        help="sign in interactively with access to all chats and channels")
    parser.add_argument("--collections", action="store_true",
                        help="also allow the private saved list and run only saved, pins and thread checks")
    parser.add_argument("--browser", choices=["chrome", "chromium", "edge", "brave", "webview2"])
    parser.add_argument("binary", type=Path)
    options = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory(prefix="mcp-check-") as directory:
            run(options.binary.resolve(), options.browser, Path(directory).resolve(), options.collections)
    except CheckFailed as error:
        raise SystemExit(str(error)) from None
    except Exception:
        # Protocol and process exceptions can contain account data.
        raise SystemExit("Local test process failed") from None
