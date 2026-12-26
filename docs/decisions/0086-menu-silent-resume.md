---
status: proposed
date: 2026-12-26
---

# ADR 0086 — Resume the saved Teams sign-in when the menu app launches

## Context

[Keeping Teams open after Stop Server](0085-menu-teams-session.md) helps
until the owner quits the app. On the next launch we could wait for an
explicit check or the first authorized request. That would keep launch
local, but the owner would have to act to find out whether Microsoft
still accepts the saved sign-in.

## Decision

On launch, reuse a verified session or try one
[silent resume](../../GLOSSARY.md#identity-and-access) for an unchecked
saved sign-in, even with the panel closed. Verify the same account and
home organization. Only **Sign In…** opens a visible browser. This extends
[ADR 0083](0083-server-startup.md) to verify even when HTTP startup is
off. Only a pending start can start HTTP after verification. Never
replay a write.

After a connection failure, allow **Retry**, the next authorized online
request or the next app launch to try again. When network access returns,
retry once for a timeout or service outage. If the menu or a client is
already verifying, wait for that attempt to finish. Combine duplicate
notifications and retry only if the connection still failed and the Mac
is online. Drop the pending retry on removal or quit.

If Microsoft requires interaction, keep **Sign In…** available even if
the owner closes the sign-in window. Suspend silent retries for that
session. For a missing browser or busy isolated profile, explain the
local problem and let the owner retry after fixing it. A network change
cannot fix either condition. A confirmed mismatch requires removal.

These menu triggers extend [ADR 0043](0043-standalone-teams-mcp.md) and
replace the explicit verification rule in [ADR 0058](0058-menu-bar.md).
MCP initialization, tool discovery and `session_status` stay local.
The [menu status checks](0076-menu-bar-readiness.md) on panel open,
**Refresh**, wake and periodic updates also stay local.

## Consequences

Launching the menu can contact Microsoft before a client connects.
The menu takes the profile lock for the attempt and keeps it even after
failure. This preserves the current result and lets the owner recover
without another process taking over. Quitting releases the profile.

If the service recovers while the Mac stays online, **Couldn't connect**
can remain until the next attempt. An outage limited to one feature
leaves the session **Signed in** with a warning.
