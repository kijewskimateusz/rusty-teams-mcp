---
status: superseded
date: 2026-12-25
superseded-by: 0094-write-deadlines.md
---

# ADR 0080 — Tell assistants where to review any pending Teams change

[ADR 0094](0094-write-deadlines.md) replaces the instruction to stop
after the first `wait_timeout` for other writes. All writes share the
same rules for timed checks. The review location, deadline and one-time
prompt still apply to every pending proposal.

[ADR 0097](0097-write-policies.md) adds guidance for checking each
action before submission. The review instructions for an existing
operation still depend on its actual state.

## Context

A chat message and a reaction can wait in the same review queue.
[ADR 0074](0074-message-sending-policy.md) gives the assistant a review
location and next step for the message. The reaction has a status and
deadline but lacks those instructions. This leaves clients guessing
whether they should direct the owner to the menu.

## Decision

Extend the existing guidance to every supported write in `pending_review`.
Return `operation_id`, `review_before`, `review_location` set to
`Teams MCP → Write Approvals` and `next_action` set to
`wait_for_owner_approval`. Use the same fields when an identical retry
or `get_operation` returns the pending operation. Stop returning the review
prompt as soon as the operation leaves that state.

Ask the assistant to name the pending action once, say that it has yet
to take effect and give the location and deadline in the owner's local
time. Follow the [existing operation](0075-wait-for-operation.md) through
`get_operation` using the same ID. Only a confirmed success allows
dependent work to proceed. Never repeat a write to check its outcome.
Use the deadline returned for each operation. Only ordinary message sends
have the automatic confirmation deadline in ADR 0075. For other writes,
stop automatic checks on the first `wait_timeout`, report the unconfirmed
outcome and keep the ID for a later lookup without `wait_seconds`.
The common review window
is tracked separately in [#38](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/38).

## Consequences

Clients can explain where to approve a reaction, a deletion or a scheduled
message using the same fields. The client controls how it presents the
prompt and whether it keeps checking. The client must request the latest
status to learn the outcome. Only the
[verified owner](0079-choose-a-proposal.md) can approve or decline in the
menu. Opening another preview leaves any approved write in progress.
Optional comments on either decision belong to
[#39](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/39).
Under [ADR 0091](0091-review-feedback.md), a requested revision after a
decline needs a new proposal and approval. The original stays rejected.
The pending prompt and the success requirement for dependent work still apply.
The existing sending policy continues to describe new messages, posts
and replies. Other actions retain their own permission checks.
