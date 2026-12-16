---
status: proposed
date: 2026-12-16
superseded-by:
---

# ADR 0051 — Separate private saved items from shared pins

## Context

The [native operations](../../crates/core/src/message_actions.rs) use a
synchronized account and its local directory. The [stdio server](0043-standalone-teams-mcp.md)
loads only requested data. The saved feed spans the account and can contain
old previews. Pins are shared with other participants. Following a thread
changes the signed-in user's notification preference.

## Decision

Require a separate opt-in for reading the saved list. Filter references by
conversation grants and the caller's filter before reading any source. Use
the same directory and history checks as a direct read. Return a preview of
the current message and skip unavailable sources. Keep only permitted
references and continuations in bounded session cursors. A pin list uses the
conversation's existing read grant. Read a thread's preference on request.

Use the [review queue](0048-mcp-reviewed-writes.md) with separate `save`,
`pin` and `follow` grants per conversation. A save targets one message and
needs no account-wide read. For shared pins, recheck the recipients and the
current chat folder or channel team thread before dispatch. Compare the
follow preference again before the first write. Check the grant generation
and deadline before sending the second write.

## Consequences

The [list tools](../../crates/teams-mcp/src/requests/collections.rs) can
return empty pages with a continuation. A channel pin is limited to a root
post. The server trusts a successful save response and refreshes the private
list only on request. A failed second follow request leaves the operation
`unknown`. Subsequent calls with its key retrieve the same result. No
synchronization loop or persistent copy of the saved list is required.
