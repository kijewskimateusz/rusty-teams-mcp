"""Opt-in, read-only Teams Web checks. Never run this script in CI.

Use an approved test account. The disposable session allows all chats and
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
from http.client import HTTPConnection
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
    def __init__(self, port, token):
        self.port = port
        self.headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json",
                        "Accept": "application/json, text/event-stream"}
        self.number = 0

    def rpc(self, method, params, notify=False):
        request = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notify:
            self.number += 1
            request["id"] = self.number
        connection = HTTPConnection("127.0.0.1", self.port, timeout=150)
        try:
            connection.request("POST", "/mcp", json.dumps(request), self.headers)
            with connection.getresponse() as response:
                require(response.status in (200, 202), "MCP request failed")
                if method == "initialize":
                    session = response.getheader("Mcp-Session-Id")
                    require(session, "Missing MCP session")
                    self.headers.update({"Mcp-Session-Id": session, "MCP-Protocol-Version": "2025-11-25"})
                if notify:
                    return
                if response.headers.get_content_type() == "text/event-stream":
                    replies = (json.loads(line[5:]) for line in response
                               if line.startswith(b"data:") and line[5:].strip())
                else:
                    replies = [json.load(response)]
                for reply in replies:
                    if reply.get("id") == self.number:
                        require("result" in reply, "MCP request failed")
                        return reply["result"]
                raise CheckFailed("Missing MCP response")
        finally:
            connection.close()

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


def run(binary, home, collections=False):
    env = {**os.environ, "TEAMS_MCP_HOME": str(home)}
    menu = binary.with_name("TeamsMCPMenu")
    require(menu.is_file(), "Choose the helper inside the matching Teams MCP app")
    print("Quit other Teams MCP menus before using the disposable test connection.", flush=True)
    input("Press Return to start the test menu. ")
    def helper(*args):
        return subprocess.check_output([binary, *args], env=env, stderr=subprocess.DEVNULL,
                                       timeout=10, text=True).strip()

    with subprocess.Popen([menu], env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as panel:
        try:
            print("Use the test menu to sign in and allow reading all chats and channels.")
            if collections:
                print("Enable Read saved messages as well.")
            input("Leave all other permissions off, choose Start Server and press Return. ")
            snapshot = json.loads(helper("menu-status"))
            require(snapshot.get("verified") and not snapshot.get("owner_only")
                    and snapshot["server"] == "active", "Expected a verified running server")
            client = Client(snapshot["http_port"], helper("menu-token"))
            client.rpc("initialize", {
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "read-check", "version": "1"},
            })
            client.rpc("notifications/initialized", {}, notify=True)
            status = client.call("session_status")
            require(status["state"] in ("ready", "degraded")
                    and status["chat_access"] == status["channel_access"] == "all"
                    and status["activity_access"] == "none"
                    and status["saved_access"] == collections
                    and not status["grants"] and not status["write"]
                    and status["write_policies"] == {
                        "create_chat": "blocked", "mark_notification_read": "blocked"
                    }, "Unexpected settings")
            if collections:
                check_collections(client)
            else:
                check_reads(client)
        finally:
            try:
                input("Confirm Remove connection in the test menu, then press Return. ")
                require(all(p.name == "p-work.lock" for p in home.iterdir()), "Session data remained")
                print("Local session removed", flush=True)
            finally:
                if panel.poll() is None:
                    panel.terminate()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", action="store_true", required=True,
                        help="sign in interactively with access to all chats and channels")
    parser.add_argument("--collections", action="store_true",
                        help="also allow the private saved list and run only saved, pins and thread checks")
    parser.add_argument("binary", type=Path)
    options = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory(prefix="mcp-check-") as directory:
            run(options.binary.resolve(), Path(directory).resolve(), options.collections)
    except CheckFailed as error:
        raise SystemExit(str(error)) from None
    except Exception:
        # Protocol and process exceptions can contain account data.
        raise SystemExit("Local test process failed") from None
