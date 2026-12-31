---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0094 — Separate the owner's decision from dispatch and confirmation

[ADR 0095](0095-review-exceptions.md#changes-during-a-request) replaces
the global switch. Turning off an exception restores review only for
that group's unexpired automatic writes. The deadlines below still apply.

## Context

A reaction and a reply can reach **Write Approvals** together and expire
five minutes apart. A single five-minute deadline for starting both
writes would give the owner less time to decide whenever another write
occupies the Teams session. After execution starts, the assistant also
needs a way to stop waiting without interrupting the write.

## Decision

Use three [deadlines](../../GLOSSARY.md#writes-and-delivery) for
[all Teams writes](../../ISSUE-38.md).

| Phase | Time available | At the deadline |
|---|---|---|
| Review | Five minutes from operation creation | Expire a proposal still awaiting the owner's decision. |
| Dispatch | 30 seconds from recorded approval, or from creation for an automatic write | Expire a queued operation without writing to Teams. |
| Confirmation | 60 seconds from the start of execution, or from rejection or expiry if execution never starts | End the assistant's active wait and preserve the operation and its outcome. |

The [menu](0079-choose-a-proposal.md) and MCP's `review_before` give the
same cutoff for recording either decision, including [explicit review](0087-explicit-message-review.md).
Time spent waiting for journal write access counts toward the cutoff.
After approval, the 30 seconds include the wait for the Teams session
and the final permission and target checks. Enter `executing` strictly
before the dispatch deadline.
All clients share the deadlines. Previews, retries and status checks
never reset them.

Only a timely decision can carry [private feedback](0091-review-feedback.md).
An approved write that misses its dispatch deadline keeps that decision.
The [five-minute feedback window](0092-feedback-access.md) still runs from
the decision, independently of confirmation.

Turning off **Skip individual approvals** moves only unexpired automatic
writes still in `queued` to `pending_review`. Count review time from
original creation and allow 30 seconds after approval. Keep individual
approvals and leave work already started or sent alone. Turning the
exception back on leaves pending proposals in review.

For a [scheduled draft](0053-mcp-scheduled-messages.md), cap both review
and dispatch at the earliest applicable delivery time, including the
original time when moving a draft later. If the cutoff passes during
preparation of a valid request, return `expired` with its operation ID
and skip review and dispatch. Distinguish missed review, dispatch and
scheduled delivery deadlines in the result.

An update or cancellation first needs a matching draft address and version.
The version covers the whole row. A changed row cannot tell us whether the
requested version was current when the call began. Keep `version_conflict`
for a mismatched version and `not_found` for an absent draft. Once validated,
an overdue request keeps its key and ID even when the queue is full.

The initial automatic write call and timed `get_operation` checks share
one confirmation deadline. Return a verified outcome as soon as possible.
If the initial call reaches the deadline, report the outcome as unconfirmed
and return the operation ID subject to the existing access checks.

An identical retry can recover a lost ID from the journal. A lookup without
`wait_seconds` can also reconcile an uncertain outcome. Both can wait longer
than 60 seconds for the shared Teams session and verification. Neither renews
the confirmation deadline or starts a second write.

This replaces the five-minute confirmation period in
[ADR 0075](0075-wait-for-operation.md) and the instruction in
[ADR 0080](0080-pending-review-guidance.md) to stop at the first
`wait_timeout` for other writes. Keep the pending review instructions,
the 1–30 second limit per call and the existing verification checks.
On `wait_timeout`, check the same ID again while time remains. On
`confirmation_timeout`, report the unconfirmed outcome and retain the
ID for a later lookup without `wait_seconds`. Never resend automatically.
Only a verified `succeeded` allows dependent work to proceed.

## Consequences

A decision in the last second still gives the server time to start.
An earlier approval can lead to earlier expiry if the server stays
busy for 30 seconds. The assistant can explain which deadline passed.

An operation that starts in time can finish its approved steps after
the dispatch deadline. For example, marking a chat as read can still
clear its unread bookmark after updating the read horizon. Keep the
existing access checks, service timeouts and seven-day deduplication
period. An interrupted write can still have an
[unknown outcome](0048-mcp-reviewed-writes.md).
