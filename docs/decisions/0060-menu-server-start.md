---
status: superseded
date: 2026-12-17
superseded-by: 0076-menu-bar-readiness.md
---

# ADR 0060 — Start one stdio session from the menu

[ADR 0076](0076-menu-bar-readiness.md) supersedes the panel's refresh policy.
[ADR 0082](0082-http-only.md) supersedes the stdio startup and attachment rules.
[ADR 0085](0085-menu-teams-session.md) replaces the verification date with
the current sign-in status.

## Context

The [menu](0058-menu-bar.md) can start the server before an MCP client
connects. Launching an ordinary stdio child would leave the menu holding its
input pipe and block the client's own process on the [session lock](0059-single-session.md).

## Decision

Start Server launches a local server that holds the existing lock and waits
for one connection. The client's usual `teams-mcp stdio` command relays its
streams over a private Unix socket, separate from owner commands. Both peers
check the macOS user. The server checks the data directory key and closes
the listener on attachment. Only the server runs the MCP handler.

Read one local snapshot before showing the panel and update it on request.
Save the last successful verification time with a digest of the account and
organization in a separate private file. The menu can show the date across
restarts without changing the settings schema or authorizing requests.

## Consequences

The menu can start a session without opening a browser or contacting Microsoft.
Closing the menu app while waiting or closing the connected client's stdin ends
the session. The usual direct stdio launch still works without the app. A
second simultaneous client still gets `profile_in_use`. The app and client
executable must both support attachment. An open panel shows a snapshot until
the user acts or reopens it.
