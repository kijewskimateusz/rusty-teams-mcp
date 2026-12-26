---
status: superseded
date: 2026-12-15
superseded-by: 0082-http-only.md
---

# ADR 0047 — Read Activity on demand and share a temporary listener

[ADR 0082](0082-http-only.md) replaces stdio EOF with MCP session
closure or expiry for ending a client's waits. An HTTP stream can
resume. The last wait still releases the shared registration.

## Context

The [standalone server](0043-standalone-teams-mcp.md) must be able to open
a mention after a restart. A push stream misses changes while it is closed.
Keeping one open indefinitely would extend the lifetime of the browser
registration beyond a client's request. An account's Activity page and
Trouter deliveries may also cover conversations outside the owner's grants.

## Decision

Read Activity directly through [ActivityFeed](../../crates/chatsvc/src/activity_feed.rs)
in the [isolated Teams Web session](0044-mcp-browser-session.md). Fetch the
read and seen horizons and up to three service pages per call. Keep the next
validated continuation and buffered results in the same process as the
[history cursors](0046-mcp-history.md). Use the feed message ID for lookup.
Map the source conversation, root and reply to a separate message address.
Expose a page-local bell count and leave both horizons unchanged.
The [desktop Activity mapping](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/activity/server.rs)
supplies the categories and navigation rules. The single-entry request uses
the [Chat Service message route](../../crates/chatsvc/src/chat_listing.rs)
with the feed conversation and its view.

Require an explicit Activity grant. Apply the conversation policy before
returning text, IDs or counts. The optional general grant covers recognized
app, team and call notifications without a conversation. An unresolved
message address or a denied conversation cannot use that grant.

Only an explicit wait opens an observer. The shared observer uses the
existing browser worker in a dedicated namespace with calling, callbacks
and presence reporting disabled. It returns metadata to Rust through
guarded in-page evaluation. A short local wait yields the tab for ordinary
requests. It performs no periodic history reads. The browser queue and
transport queue each hold at most 200 items. The session keeps up to
256 permitted changes and coalesces identical targets, kinds and versions.

The last wait releases its registration on completion, cancellation or EOF.
The input transport signals EOF before the MCP library drains pending replies.
An owner grant change invalidates all existing waits. The server verifies
the account again before returning identifiers. No message bodies or
durable event log are needed for replay.

## Consequences

An event cursor is valid only for a continuous period of observation.
After a gap, a wait returns a warning and refresh suggestions with the next
event or timeout. This also applies to sequential calls after the previous
listener stopped. An edit, deletion, reaction or reported loss invalidates
buffered pages and local search results. A new read reconstructs current
state to the extent Teams still exposes it. It cannot prove the order of
changes during an interruption.

The observer is optional. Organization policy can prevent registration
while still allowing Activity and history reads. The read-only tools never
acknowledge a message or mark a notification as read. Trouter registration,
protocol acknowledgements and deregistration still produce network traffic.
The [Teams Web check](../../crates/teams-mcp/README.md#teams-web-verification)
confirmed that a wait can deliver an event and still require a refresh.
