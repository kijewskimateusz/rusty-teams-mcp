---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0092 — Limit private feedback to the requesting assistant for five minutes

## Context

Two agents can check the same operation. The server [shares status
lookups](../../crates/teams-mcp/src/manager.rs) across authorized callers.
Putting a comment in that result would disclose it to both agents.
An [MCP session](0082-http-only.md) can serve more than one task, and a
client can also reconnect or make stateless requests. An owner can decide
between two calls when nobody is actively waiting.

## Decision

After verifying the owner and the selected proposal's proof, include the
[manual decision](0091-review-feedback.md) in the existing
[operation journal](0048-mcp-reviewed-writes.md) update. Release feedback
only after recording the decision. Any caller authorized for the operation
can read that decision for the remaining journal lifetime, up to seven
days from creation. Never infer approval from a successful write or from
a record created before this change.

Give the original caller a random `feedback_key` when its operation enters
review, including an automatic write returned to review before dispatch.
The owner may already have decided by the time the first response leaves.
Return the operation ID, current authorized status and key even then.
An empty comment leaves the key unusable. Never include the key in a
status lookup or reissue it on an identical retry. Keep it separate from
the owner's one-use proof and the client's idempotency key.

Pass the key alongside `operation_id` on immediate or timed `get_operation`
calls. After the ordinary account and scope checks, attach the comment
only to the individual caller's matching result. A missing, incorrect
or expired key yields ordinary status with no indication of whether
feedback exists. Keep the text and key out of shared results, Teams
requests, logs and persistent storage.

Keep nonempty comments in bounded server memory for five minutes from
the recorded decision. Repeated reads never extend that deadline.
Check expiry when releasing the result and schedule cleanup at expiry
without polling. Clear affected entries on loss of required access.
Clear all on loss of verification, token rotation, server stop or logout.
Restoring access cannot restore discarded comments.

[ADR 0093](0093-feedback-receipt.md) adds an acknowledgement code to
the private response and a receipt visible to the owner. Both share
the comment's original expiry and access checks. Ordinary status still
reveals nothing about the presence of feedback.

## Consequences

- The assistant can resume with its key during the same five-minute
  window. Losing the first response loses access to the comment.
  Anyone who obtains the key and has the required access can read it.
- The ordinary status check carries the extra argument. Retrieving the
  comment adds no Teams request, journal write or polling loop.
- Expiry governs new reads. A transport resuming an earlier response
  or a client retaining tool history can still hold a delivered copy.
