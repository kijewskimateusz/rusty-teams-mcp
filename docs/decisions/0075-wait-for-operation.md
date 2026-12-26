---
status: superseded
date: 2026-12-24
superseded-by: 0094-write-deadlines.md
---

# ADR 0075 — Wait for a message outcome by operation ID

[ADR 0080](0080-pending-review-guidance.md) extends pending review
instructions to other writes. [ADR 0081](0081-message-approval-scope.md)
clarifies which content and destination the owner approves.
[ADR 0094](0094-write-deadlines.md) replaces the shared cutoff for approval
and dispatch with separate deadlines and sets a 60-second confirmation
period for all writes. The private decision proof, operation ID and limits on
individual status checks remain in effect.

## Context

An assistant asked to send a message and then close a task needs to know
when Teams accepts the message. An owner can approve it and the send can
still fail. Holding the initial send call open would delay the prompt to
open **Write Approvals**. Repeated [status checks](../../crates/teams-mcp/src/manager/dispatch.rs)
verify the account online and use the same Teams session as the send.
The [Teams event listener](0047-mcp-activity-and-events.md) cannot observe
local approval decisions.

If the assistant waits five minutes but the menu allows ten, the owner
can approve a message after the assistant has abandoned the dependent task.

## Decision

Keep the private menu review from [ADR 0063](0063-menu-message-review.md).
The owner reviews the exact content and destination in **Write Approvals**.
Only the owner can approve or decline the proposal. Closing the preview
leaves it pending. Keep the one-use proof private.

Replace the ten-minute review period for `write_message`,
`post_to_channel` and `reply_to_message` with five minutes from operation
creation. The menu and `review_before` use the same deadline. Approval,
retries and status checks never extend it. If dispatch has not started
by then, expire the proposal and remove it from the queue. Other actions
keep their existing deadlines. The journal still retains the operation
record without the message body for up to seven days.

Return the [pending operation](0074-message-sending-policy.md) immediately.
Guide the assistant to call `get_operation` with the same `operation_id`
and `wait_seconds` from 1 to 30 at a time. Omitting `wait_seconds`
preserves the existing status check.

Wait locally without holding the browser session lock. Wake on a state
change and keep the existing identity and access checks before releasing
a result. Report meaningful changes to the user. Repeating a status
check with the same result needs no reminder.

An approved message can still expire while `queued`. When the server
first moves the operation to `executing`, start a single five-minute
confirmation period. It includes time spent waiting for the browser and
verifying the result. All status checks share that deadline, even if a
client observes the transition late. The assistant therefore waits at
most ten minutes from creation and less if dispatch starts early.

Distinguish a single check that ran out of time from the end of the
confirmation period. In the first case, the assistant can check the same
ID again within the remaining time. In the second, tell the user that
the outcome is unconfirmed, keep the ID for a later status check and
stop dependent work. Ending the wait leaves the write and its recorded
outcome alone.

Perform dependent steps only after `succeeded`. For `rejected`, `expired`
or `failed`, explain the outcome and stop dependent work. For `unknown`,
use the [existing delivery checks](0048-mcp-reviewed-writes.md) on the
original operation. If the outcome remains uncertain, report that
uncertainty and never resend automatically.

## Consequences

- The client can explain what the owner needs to do while the message
  is still unsent. The client controls how it presents that prompt and
  whether it keeps waiting.
- A timeout on a single check can leave a proposal pending or a write
  in progress. Only the operation's state can establish expiry or success.
- The assistant follows the outcome of that message. Written feedback
  from the owner and revision of a declined message are separate work.
  [ADR 0091](0091-review-feedback.md) adds the owner's decision and optional
  feedback to status checks for the requesting assistant. Waiting limits
  and the success requirement for dependent work stay the same.
