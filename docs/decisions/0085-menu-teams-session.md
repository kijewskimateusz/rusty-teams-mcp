---
status: proposed
date: 2026-12-25
---

# ADR 0085 — Keep the Teams session open when the owner stops MCP

## Context

The [macOS menu](0058-menu-bar.md) can verify the owner before any MCP
client connects. Originally **Stop Server** also closed the browser that holds
that verification. The owner may have to repeat sign-in or MFA just to
start the server again.

[Issue #22](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/22)
asked the menu to show when the last check succeeded. We considered
keeping the existing browser shutdown and showing that result on reopen.
The owner would still have to verify again to edit permissions. Keeping
the session open lets the owner manage permissions while MCP is stopped.

[ADR 0082](0082-http-only.md) gives several clients independent HTTP
sessions. The [implementation plan](../../ISSUE-22.md) distinguishes
stopping their shared server from closing any one connection.

## Decision

The menu starts [Streamable HTTP](0061-streamable-http.md) with a
verified [Teams session](0059-single-session.md). If verification
is lost, HTTP stays running. Block access to Teams data until verification
succeeds again. Clients can then resume work without a server restart.
Expired approvals stay expired.

**Stop Server** disconnects clients, ends their sessions and waits, and
expires unsent proposals. The menu keeps the Teams session open so the
verified owner can still manage permissions. The owner can stop MCP
while sign-in or [silent resume](0086-menu-silent-resume.md) continues.
**Quit** also closes the managed browser and releases the profile.
Both actions preserve the profile. Only confirmed **Remove connection…**
clears it.

Disconnect clients without waiting for Teams. If a read has already
started checking the identity of the retained session, let that check
finish within its deadline. Honor the result only for the same Teams
session, even if the owner restarted MCP in the meantime. Cancel further
work for the read and discard its data. Park the tab once it is idle.

Ending one MCP session leaves the server running, even if it was the
last client. Pending proposals keep their original deadline. Stopping
the server disables [automatic startup](0083-server-startup.md).

Show the current sign-in state and the action the owner can take. We
dropped the date from the panel because a previous success cannot tell
the owner whether the session still works. Keep `last_verified_at`
available through `session_status` as historical information. It cannot
authorize access.

This replaces the date display in
[ADR 0060](0060-menu-server-start.md).
Keep the account and home organization checks in
[ADR 0044](0044-mcp-browser-session.md).
A confirmed mismatch still requires local removal.

## Consequences

The panel always shows the Teams sign-in and MCP server status separately.
The menu shows **Sign-in saved** for an account awaiting verification.
Connection errors belong to the current process. A confirmed account
or organization mismatch still blocks access across restarts.

The isolated browser can use memory and network resources while MCP is
stopped. Quitting the app lets the owner release those resources without
removing the connection.
