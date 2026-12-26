---
status: superseded
date: 2026-12-16
superseded-by: 0082-http-only.md
---

# ADR 0059 — Use one Teams session per installation

[ADR 0082](0082-http-only.md) replaces the single-client stdio restriction.
Multiple MCP sessions share the installation's Teams session, profile lock,
grants and operation journal.

## Context

The pilot uses one work or school account per installation. Separate Macs
already keep their own Teams Web credentials. A profile name complicated
client configuration and allowed a menu command to target the wrong account.

## Decision

This replaces named profile selection in the [stdio design](0043-standalone-teams-mcp.md)
and [menu](0058-menu-bar.md). Use one isolated browser directory, one account
and organization binding, one set of grants, one operation journal and one
server lock in the installation's private data directory. Keep the existing
`p-work.*` paths so upgrades retain the browser data and stable lock inode.
Never enumerate, adopt, merge or delete files for other names.

Reject old command arguments and named owner requests before acting. Bind
owner commands to the same macOS user and the data directory's device and
inode. Return one status object. The English menu shows the server and
sign-in state without displaying an account identifier or a profile selector.

## Consequences

Clients must [remove the old arguments](../../crates/teams-mcp/README.md#upgrading-from-named-profiles).
One live stdio process can own the session at a time. A second gets
`profile_in_use`. Subsequent connections use the same stored grants. The
offline demo never opens the session. Quitting the menu stops the live
server without signing out. Changing accounts requires explicit local logout
and a new sign-in. Logout deletes the current session and its journal.
