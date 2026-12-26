---
status: superseded
date: 2026-12-16
superseded-by: 0095-review-exceptions.md
---

# ADR 0053 — Keep scheduled delivery in Teams and scope channel notifications

[ADR 0094](0094-write-deadlines.md) caps review and dispatch at the earliest
applicable delivery time and covers expiry during preparation. The address,
version and delivery checks below still apply. Teams still delivers the draft.

[ADR 0095](0095-review-exceptions.md) replaces the time limit on automatic
review exceptions with one standing choice for creating, updating and
cancelling scheduled messages. Draft access, version checks, Teams
delivery and the separate notification settings remain unchanged.

## Context

The stdio process can exit at any time. Microsoft describes automatic delivery,
editing and cancellation for [chats](https://support.microsoft.com/en-us/teams/chat/schedule-chat-messages-in-microsoft-teams)
and [channels](https://support.microsoft.com/en-us/teams/teams-channels/schedule-channel-messages-in-microsoft-teams).
The [native draft feed](../../crates/chatsvc/src/drafts.rs) is private and
account-wide. A successful creation response omits the service draft ID.
Personal channel notifications are independent of Activity and thread follows.

## Decision

Use the [native addresses](../../crates/core/src/scheduled.rs) and submit a
single Teams scheduled draft. Keep the existing interactive sign-in, review
and [operation journal](0048-mcp-reviewed-writes.md). Store a client ID,
time and digest before sending. Reconcile creation by that ID and verified
destination, time and content. For updates also check the existing draft ID
and client ID. A successful DELETE confirms cancellation. An absent draft
alone proves neither cancellation nor delivery.

Grant private draft reads or management per conversation. Filter before
buffering, never index draft text and require a fresh version for changes.
Short automatic grants only cover sends due within the grant. A later send
requires an explicit review. Check membership again before dispatch. Teams
controls membership and delivery after accepting the draft.

Read personal settings in [the native order](../../crates/core/src/folders.rs)
and write the [Teams property](../../crates/chatsvc/src/channel_notifications.rs)
with a separate grant. Keep channel visibility, per-post follows and
read state independent.

## Consequences

There is no local timer, outbox daemon or fallback to immediate delivery.
Closing the browser, ending a grant or removing the profile leaves accepted
drafts in Teams. Cancellation requires another authorized action before the
deadline. The server reports the accepted schedule separately from the
eventual post. The live acceptance test must observe a post timestamped
between process shutdown and restart in an approved destination.
