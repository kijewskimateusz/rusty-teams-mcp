---
status: proposed
date: 2026-12-25
superseded-by:
---

# ADR 0079 — Let the owner choose which Teams change to review

## Context

Two assistants can request changes at the same time. Opening only the
oldest request hides the rest of the queue. Always opening a list adds
a step for a single request. Waiting for Teams to finish a send can
also leave the owner unable to review the next request.

## Decision

When the verified owner opens **Write Approvals**, show a single pending
proposal directly. With several requests, keep the review queue in
arrival order across clients, oldest first. Include the action, target,
a single line of context when available and the local deadline in each
summary. Keep insertion order even when two requests have the same timestamp.

Expand the oldest proposal in place only on entry. The owner can review and
decide on any proposal in any order. Opening another row collapses the
previous preview and expands the selected row in its original position.
New arrivals leave the current selection alone.

Open a proposal by operation ID. If it has left the queue, explain that
it is unavailable. Never substitute another proposal or apply a decision
to a list position.

Show what will change and where, with context specific to the action.
For example, show a reaction beside the message it targets and a deletion
with the message that will disappear. Name the action on the confirmation
button. Keep technical details collapsed by default.
For edits, start **Details** with a plain-language explanation of what
happens to the original subject and mentions.

Use the [private owner channel](0048-mcp-reviewed-writes.md) for the list,
preview and decision. Only the selected preview carries its one-use proof.
Closing a preview leaves the proposal pending. Each decision applies to
one proposal, even when two summaries look identical.

Once the server acknowledges an approval or decline, remove just that
proposal. Leave the remaining rows in their original order, all collapsed,
even when only one remains. The owner can open any row immediately while
Teams processes an approved write. Reopening **Write Approvals** starts
with the oldest pending proposal expanded again.

Each decision requires a fresh gesture. A double-click or a held key
must never decide two proposals. A change in the pending count cannot
confirm a decision if the acknowledgement was lost.
Clear the private preview and show a warning even on the offline dashboard.
Keep only the fact that a decision was unconfirmed until the owner dismisses
the warning or quits the app.

## Consequences

The private owner channel needs to acknowledge the recorded decision
while Teams is still processing the change. A queued write can still
expire or fail. The [assistant](0080-pending-review-guidance.md) checks
the outcome by operation ID. The extra click between decisions lets the
owner skip a request and keeps a new confirmation button from appearing
under the pointer.

The [menu bar indicator](0076-menu-bar-readiness.md) still reports the
pending count across clients. Background status checks fetch no summaries,
content or approval proofs. This adds neither system notifications nor a
history of completed operations. [Issue #20](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/20)
leaves the choice of which actions require review to
[#36](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/36).

[ADR 0090](0090-review-feedback.md) adds optional private feedback to
either decision in the selected preview. Queue order, the one-use proof
and acknowledgement before delivery stay the same.
[ADR 0092](0092-feedback-receipt.md) shows one temporary receipt status
after a commented decision. It adds no completed rows to the queue and
leaves the warning for an unconfirmed decision independent of receipt.
