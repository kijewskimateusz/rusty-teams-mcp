---
status: superseded
date: 2026-12-24
superseded-by: 0095-review-exceptions.md
---

# ADR 0074 — Distinguish sending policy from the outcome of a message

[ADR 0080](0080-pending-review-guidance.md) extends the pending review
instructions to every write. The sending policy and the explanation of
a blocked send still apply only to chat messages, channel posts and replies.

[ADR 0087](0087-explicit-message-review.md) lets a user require approval
for one of those messages even when the policy is `direct`. The policy
still describes the default for a new send. A blocked send stays blocked.

[ADR 0091](0091-review-feedback.md) requires individual approval for a
revision requested when declining a message. The policy for ordinary
new messages and the access checks stay the same.

[ADR 0095](0095-review-exceptions.md) supersedes the assumption that one
policy covers both new messages and replies in a conversation.
[ADR 0097](0097-write-policies.md) replaces `sending_policy` with
`write_policies` and adds `unsupported` for inapplicable actions. The
three outcomes for supported sends, current access checks and distinction
between a new request and an existing operation still apply. The
explanation of blocked ordinary sends remains specific to those sends.

## Context

An assistant can read chats A and B while the owner permits sending only
to A. Both chats share the same list of MCP tools. A summary such as
`send_chats: selected` leaves the assistant guessing which chat allows a
message. Trying a send to find out can publish it immediately.

The owner may also enable automatic sending while a proposal is pending.
That proposal still needs a decision. Inferring its state from the current
settings would give the wrong answer.

## Decision

Expose [sending policy](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/17)
on each readable conversation in `list_chats`, `list_channels` and
`get_conversation`. A client that knows the conversation ID can use
`get_conversation` alone. Return one `sending_policy` value using the
current local permissions when releasing the result, including on later
pages.

| Value | Meaning for a new message |
|---|---|
| `blocked` | The owner has not granted sending here. |
| `approval_required` | The assistant can submit the message for owner approval. |
| `direct` | The assistant can send without individual approval. |

This covers `write_message`, `post_to_channel` and `reply_to_message`,
including supported mentions and images. Forwards, file uploads and
scheduled messages have additional grant requirements.

Keep the [review and delivery checks](0048-mcp-reviewed-writes.md).
Explain in each send tool's description that `approval_required` allows
submission. For a question about permission, use the policy alone.
For an explicit request to send a permitted message, submit it once
without requiring a preliminary lookup or extra confirmation in chat.

For these three tools, a `pending_review` result includes `operation_id`,
`review_before`, `review_location` set to `Teams MCP → Write Approvals`
and `next_action` set to `wait_for_owner_approval`. Return the same guidance
when `get_operation` finds the message still awaiting a decision.
Tell the user once that the message is unsent, where to review it and
when it expires. Then [wait for the outcome](0075-wait-for-operation.md)
using the operation ID. Stop returning the review prompt once the
operation leaves `pending_review`.

When local permissions block sending to a readable conversation before
this call creates an operation, keep `code: access_denied` and add
`reason: sending_not_allowed`, `operation_created: false` and
`next_action: check_send_permissions`. Restrict this explanation to that
case. Keep conversations outside read access private.

## Consequences

- The owner can change permissions between a check and a send. The policy
  describes a new request at the time of the check. It cannot guarantee
  that a later request will enter review. [#28](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/28)
  covers a request that explicitly requires individual approval.
- For a confirmed local block, explain that this attempt created no
  approval request. Point to **Send** under **Permissions** in the
  appropriate category, **Chats** or **Channels**. Do not try another
  tool to bypass the block.
- A generic denial can occur after submission. Even a confirmed local
  block on a retry says nothing about an earlier attempt with the same key.
