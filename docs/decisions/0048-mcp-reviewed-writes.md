---
status: superseded
date: 2026-12-15
superseded-by: 0081-message-approval-scope.md
---

# ADR 0048 — Review Teams writes outside MCP and reconcile interrupted delivery

[ADR 0081](0081-message-approval-scope.md) supersedes part of the dispatch
comparison for ordinary sends. Group and channel membership and quoted
text may change during review. The address, one-to-one recipient, authored
content, account, permissions and explicit mentions remain bound to the
proposal. Other writes retain their existing checks.

[ADR 0087](0087-explicit-message-review.md) requires owner approval for
a message submitted with an explicit request for review even when the
global review exception is on. Only the owner can approve the proposal.
Retry matching includes the explicit requirement. Ordinary requests keep
their existing digests.

[ADR 0092](0092-feedback-access.md) adds the manual decision to the
journal. Feedback and its key stay in memory. Journal retention,
deduplication and dispatch checks stay the same.

[ADR 0095](0095-review-exceptions.md) replaces temporary exceptions in a
single conversation with standing choices for the profile. One-use
approvals, dispatch checks and journal recovery still apply.

## Context

The [stdio process](0043-standalone-teams-mcp.md) has no desktop outbox or
review panel. An MCP client can retry after losing an answer or disconnect
just as Teams accepts a request. A second POST can duplicate a message.
A cached quote, conversation membership or message version can also change
while the owner is deciding.

## Decision

Keep directory, creation, sending, reaction, edit, soft delete, restoration,
read state and Activity permissions separate. The profile defaults to no
grants. A conversation write requires read access and an exact conversation
grant. Creation accepts explicit directory IDs and confers no extra access.
Only the owner channel changes policy or approves a pending proposal.
Client-supplied names and requests for an exception have no authority.

The [terminal command](../../crates/teams-mcp/src/control.rs) shows the
address, proposed action, resolved recipients, version, original excerpt and
first-frame thumbnails where applicable. A one-use proof binds the decision
to a specific proposal in memory. The owner can configure a review exception
explicitly. A temporary exception is limited to previously enabled actions
in one conversation, for at most eight hours in the running process.
The terminal and private socket share the operating system user's authority.
Independent approval requires isolating an agent with shell access from the
profile and owner channel.

[Dispatch](../../crates/teams-mcp/src/manager/dispatch.rs) serializes work
on the verified session and compares a newly resolved destination with the
reviewed one before the first change. Use existing Rusty Teams adapters
for [quotes and images](../../crates/core/src/chat_send.rs),
[channel posts](../../crates/graph/src/writes.rs),
[Chat Service writes](../../crates/chatsvc/src/messages.rs),
[chat membership](../../crates/chatsvc/src/members.rs),
[read horizons](../../crates/chatsvc/src/conversations.rs) and
[Activity](../../crates/chatsvc/src/activity_feed.rs).
A missing quote or ambiguous parent fails the request. An edit that would
discard unsupported content fails before dispatch.

Reserve a key per profile, account and organization in a separate
[SQLite ledger](../../crates/teams-mcp/src/manager/journal.rs). Keep
parameter and key digests, addresses, client message IDs, states, timestamps
and receipt metadata for seven days, pruning on use. Only the bounded
in-memory queue retains proposed text and images. The ledger records
`executing` before dispatch and the service acknowledgement before refresh.
After restart or a failed state update, expire unsent proposals and treat an
interrupted dispatch as `unknown`. Never reconstruct the queue from storage.
Logout removes the ledger along with the profile.

## Consequences

- Losing an acknowledgement can leave an operation uncertain. The server
  can confirm a Chat Service send by finding the same client ID and author
  in that conversation. Matching text alone is insufficient. Other uncertain
  writes may require manual verification. No status request replays a write.
- A successful acknowledgement with a stale or missing read returns
  `cache_pending`. Checking the operation can complete the refresh later.
  Version checks cannot eliminate a race on endpoints without conditional writes.
- Several requests may be necessary for a single operation. An uploaded file
  can outlive a failed message submission. A failure clearing an unread bookmark
  after writing the horizon leaves the combined result uncertain.
- Existing clients retain the read-only default. The [synthetic tests](../../crates/teams-mcp/src/browser_session/changes.rs)
  exercise the MCP router, local owner channel and Teams request shapes. A
  [Teams Web check](../../crates/teams-mcp/README.md#teams-web-verification)
  confirmed a quoted reply and restoration of an edited self note on one
  permitted account. Other tenants may restrict writes or omit the author
  or version needed to restore a message.
