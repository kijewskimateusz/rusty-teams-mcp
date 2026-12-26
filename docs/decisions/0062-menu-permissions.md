---
status: superseded
date: 2026-12-17
superseded-by: 0095-review-exceptions.md
---

# ADR 0062 — Manage access and direct sending from the menu

[ADR 0087](0087-explicit-message-review.md) lets a user require approval
for one chat message, channel post or reply even when direct sending is
enabled. The owner's setting and grants stay unchanged. Read and send
access are still checked at submission and dispatch.

[ADR 0095](0095-review-exceptions.md) replaces the single send exception
with separate choices for new chat messages, channel posts and replies.
It resets choices on loss of the last permitted action in a group and
leaves unrelated work in place when permissions change.
The private owner channel, revision checks and grant checks remain in force.

## Context

The owner wants to control access from the [macOS menu](0058-menu-bar.md)
and opt into sending messages without reviewing each one. The CLI can already
grant access to specific conversations. Sending complete lists from an old
panel could overwrite newer choices or grant access to the wrong account.

## Decision

Use an owner-only command on the existing local control channel. Return
category summaries and a digest of the account-bound settings. Apply edits
under the profile lock, reject stale revisions and preserve omitted settings.
A running server invalidates outstanding work and announces tool changes.
No MCP tool manages these permissions.

Extend the [write policy](0048-mcp-reviewed-writes.md) with a single persistent
review exception for the send operation. Direct sending starts disabled.
The owner explicitly enables it for the readable chats and channels shared by
all clients. Check the target against read access on submission and dispatch.
Keep recipient, identity, retry and journal checks. Each other operation
continues to require its own grants.

## Consequences

The menu shows existing CLI selections without requesting their IDs.
Direct sending and individual CLI send rules are mutually exclusive.
Changing the conversation scope resets direct sending unless the owner
selects it again for that scope. A CLI send rule returns to individual
grants. A policy reset, account mismatch or logout clears the exception.
