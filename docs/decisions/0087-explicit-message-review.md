---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0087 — Require owner approval for a single message

[ADR 0091](0091-review-feedback.md) extends when the assistant must use
this option. A correction requested in private feedback on a declined
message also requires fresh approval. Ordinary sends, permission checks
and retry matching keep the rules below.

[ADR 0094](0094-write-deadlines.md) updates the deadlines referenced below
for both explicit and default review. The approval requirement and retry
matching rules stay the same.

[ADR 0095](0095-review-exceptions.md) replaces the global switch with
action groups. An explicit request for approval still overrides the
group's exception. [ADR 0097](0097-write-policies.md) changes how clients
read that default and leaves the submission and retry rules intact.

## Context

The [sending policy](0074-message-sending-policy.md) can change between
a read and a send. Even a recent `approval_required` result cannot satisfy
[a request to send only after approval](../../ISSUE-28.md). Toggling
**Skip individual approvals** would affect every connected client.
Separate tools for submitting proposals would duplicate the three input
schemas and their destination rules.

## Decision

Extend ADR 0074 with an optional boolean `require_approval` on
`write_message`, `post_to_channel` and `reply_to_message`. Use `true`
only when the user explicitly requests review. Omission and `false` keep
the owner's policy. Reject all other values, including `null`.

Check access first. An authorized send can proceed automatically only
when the owner's policy allows it and the request does not require
approval. Apply that rule both when [preparing the preview](../../crates/teams-mcp/src/manager/dispatch.rs)
and when [reserving the operation](../../crates/teams-mcp/src/manager/journal.rs).
Record an explicit request as pending from the start. A settings change
cannot turn it into an automatic send. If registration fails, stop.

For [retry matching](0048-mcp-reviewed-writes.md), include the explicit
requirement in the request digest. Omit the default from the serialized
intent so existing ordinary requests retain their digests. Keep the
owner's mutable settings outside that digest. During deduplication, an
authorized retry with the same key and arguments returns the original
operation. Changing the requirement with that key gives
`idempotency_conflict` in either direction.

## Consequences

The [owner's queue](0079-choose-a-proposal.md), [pending instructions](0080-pending-review-guidance.md),
[deadlines](0075-wait-for-operation.md) and [dispatch checks](0081-message-approval-scope.md)
stay the same. The option grants no access, changes no settings and
adds nothing to the Teams message.

The assistant must preserve the user's instruction on submission. If
the client omits the option, the server sees an ordinary request. Never
retry without the requirement. After a confirmed rejection or expiry,
an explicit request to try again needs a new key and a new approval.
