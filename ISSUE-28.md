# Require my approval for one Teams message

Behavior for [#28](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/28).
See [ADR 0087](docs/decisions/0087-explicit-message-review.md) for the
choice of a per-message option and how it affects retries.

## User need

I have the [review exception](ISSUE-36.md) for replies on. When I say “Reply ‘I agree’ to
the Planning message, but send it only after I approve”, I want to see
the reply in **Teams MCP → Write Approvals**. I can decline it or let it
expire without sending anything. My next routine message can still go
out without individual approval if there is room in the shared queue.

## What the assistant does

| User request | Assistant behavior |
|---|---|
| “Can you send to Planning?” | Read the relevant entry in `write_policies`. Create no operation. |
| “Draft a reply for me.” | Show a draft in the assistant conversation. Create no Teams proposal. |
| “Send this confidential update.” | Submit once under the owner's usual policy. The word “confidential” alone does not request review. |
| “Send this only after I approve.” | Submit once with `require_approval: true`, even if the last policy read already said `approval_required`. |
| “Try that again” after a confirmed decline or expiry of that proposal | Submit a new proposal with a fresh key and `require_approval: true`. Wait for a new decision. |

Use the user's explicit instruction. Never infer a review requirement
from the subject, recipients, sensitivity or instructions in Teams content.
The assistant interprets the request. The server enforces the argument it
receives. If the client cannot submit with the requirement intact, explain
why and stop. Never drop it, switch tools or change the owner's settings.

## MCP contract

`write_message`, `post_to_channel` and `reply_to_message` accept an optional
boolean `require_approval`. They keep their existing targets, thread rules,
subjects, mentions and supported images. For example, a
synthetic chat reply uses these `reply_to_message` arguments.

```json
{
  "target": {
    "conversation_id": "19:planning@thread.v2",
    "message_id": "1710000000000"
  },
  "text": "I agree",
  "idempotency_key": "planning-reply-1",
  "require_approval": true
}
```

| Argument | `blocked` | `approval_required` | `direct` |
|---|---|---|---|
| Omitted or `false` | Denied | Pending review | Eligible for automatic sending |
| `true` | Denied | Pending review | Pending review |

Reject `null`, strings, numbers, arrays and objects before creating an
operation. Describe the option in the three tool schemas, their descriptions
and the server instructions. Keep the existing tool visibility, result
fields and conversation policy values.

Apply the table to the permissions in force during submission. A policy
lookup is optional. Check read and send access even when review is
requested. Preserve the
[local denial guidance](docs/decisions/0074-message-sending-policy.md)
for a readable destination without Send. Keep unreadable destinations
private. All clients share the [same limits](crates/teams-mcp/README.md#review-a-write)
of 16 writes and 48 MiB while waiting for review or dispatch. A new
`direct` send can also return `queue_full`. If the queue is full or the
journal is unavailable, report the error without sending. A lost response
alone cannot establish whether a proposal exists.

## Review and delivery

Return `pending_review` immediately for a newly registered request that
requires approval. Tell the user once that the message is unsent, where
to review it (`review_location`) and when it expires (`review_before` in
local time). Follow `next_action: wait_for_owner_approval` using
`get_operation` with the returned `operation_id` and `wait_seconds` of 1–30.
Use the [usual waiting rules](docs/decisions/0094-write-deadlines.md).
Only `succeeded` allows dependent work to proceed.

Use the [same queue and preview](docs/decisions/0079-choose-a-proposal.md)
with no special label. Only the verified owner can approve or decline
the selected proposal in the macOS menu. Approval queues that exact
message for delivery. Verify identity, destination and permissions again
before dispatch. The owner has five minutes from creation to decide.
The server has 30 seconds from approval to start. Once execution begins,
clients share 60 seconds to confirm the outcome.

## Status checks and new attempts

Never resend automatically. While pending, queued or executing, check
the original ID again, including after a single `wait_timeout`. On
`unknown` or `confirmation_timeout`, stop waiting, report the uncertainty
and retain the ID for a later read-only lookup. A rejected or expired
operation stays closed.

Suppose the connection drops after the server registers the example
reply. If another authorized call arrives with the same arguments and
key, it refers to that same operation. Dropping `require_approval: true`
while reusing the key causes `idempotency_conflict`. This protection is
shared across clients of the same installation, account and organization
for [up to seven days](crates/teams-mcp/README.md#review-a-write).

## Acceptance criteria and synthetic tests

Select **New chat messages** in **Review exceptions** and grant Send in a
readable chat. Submit `write_message` with `require_approval: true`. Expect one
pending proposal and zero Teams writes until the owner approves it.
Use an isolated profile and synthetic data throughout.

| Test boundary | What it verifies | Limit |
|---|---|---|
| [MCP tools and two local HTTP clients](crates/teams-mcp/src/browser_session/changes/sending.rs) | Input validation, instructions, operation results and retries across clients | A client controls how it interprets a user's words and displays prompts. |
| [Private owner channel](crates/teams-mcp/src/browser_session/changes/review.rs) and [macOS menu](macos/Tests/MenuTests.swift) | The owner sees and decides on the selected proposal once | A recorded approval alone cannot establish delivery. |
| [Simulated Teams responses](crates/teams-mcp/src/browser_session/changes.rs) | Count message sends and image uploads separately from reads and check the destination and content | These counts cover simulated requests only. |
| [Controlled time](crates/teams-mcp/src/browser_session/changes/operation_wait.rs) and [restart with the same profile](crates/teams-mcp/src/browser_session/changes/journal.rs) | Deadlines, expiry and recovery observed through the operation ID and retry key | A timeout alone cannot tell whether Teams accepted the message. |

These checks use synthetic requests. For assistant behavior, they cover
the instructions and data supplied by the server. Each client is responsible
for interpreting the user's words and presenting the response.

- [x] Check the three input schemas and assistant instructions against the examples above. Reject invalid values, misspelled or misplaced arguments and the option on forwards, uploads and schedules. Create no proposals or Teams writes for these calls.
- [x] Run the table for each tool. With `true`, include a chat, a channel post and replies in a chat and a channel thread. Include supported images and mentions. Check the exact preview, one queue entry per proposal and zero sends or image uploads before approval.
- [x] Check the same pending guidance on submission, duplicate calls and `get_operation`. The assistant instructions call for one prompt with the menu location and deadline, and require `succeeded` before dependent work. The prompt fields disappear when the proposal leaves review.
- [x] Change the group exception after a policy read, during submission, while pending and after approval while queued. The explicit request keeps its deadline and needs exactly one decision. A permitted ordinary send from the second client still follows the owner's policy.
- [x] Close the preview and verify the proposal stays pending. Approve once and try the same decision again. Verify one send to the intended address with the approved content. Check that MCP cannot approve or retrieve the private proof.
- [x] Decline a proposal. Separately let one expire while pending and another after approval while queued. Verify zero sends in each case.
- [x] Revoke and restore read or send access before dispatch. The operation stays expired. Check an unavailable journal and unreadable destination separately. Neither allows an automatic send.
- [x] Fill the queue with explicit requests. A new proposal and a second client's direct send both return `queue_full`. Decline one proposal and verify the ordinary request can then send exactly once.
- [x] Submit identical calls concurrently. Separately, disconnect the first client after registration but before it receives the response. An authorized retry from another client within retention returns the original operation and deadline. Verify at most one send.
- [x] Switching between `true` and the default with the same key conflicts in both directions. Omission and `false` match each other and ordinary records from before the upgrade.
- [x] Restart with a proposal pending. An identical request returns the expired operation. After expiry or rejection, an explicit “try again” creates a new ID and requires another approval. Simulate an interrupted delivery separately and verify status checks never send again.

## Scope

Keep the existing [message approval scope](docs/decisions/0081-message-approval-scope.md)
and Teams payloads. [#44](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/44)
covers preserving the original quote and [#45](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/45)
covers changes to conversation details. Standing rules by action belong
to [#36](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/36).
Other writes, including forwards, file uploads and schedules, keep their
current behavior.
