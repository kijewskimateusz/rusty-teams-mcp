# Help assistants distinguish messages that need approval from messages they cannot send

Local draft for [#17](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/17).
Related records cover [delivery checks](docs/decisions/0048-mcp-reviewed-writes.md),
[sending policy](docs/decisions/0074-message-sending-policy.md) and
[waiting for the outcome](docs/decisions/0075-wait-for-operation.md).

[#38](ISSUE-38.md) and [ADR 0094](docs/decisions/0094-write-deadlines.md)
replace the review, dispatch and confirmation limits below, including the
examples and the ten-minute total. The per-call limit, operation ID and
verification rules still apply.

---

[Issue #36](ISSUE-36.md) replaces the global switch and `sending_policy`
described below. See the [current client contract](crates/teams-mcp/README.md#can-i-send-a-message)
for separate policies on new messages, posts and replies.

## User need

I let my assistant read two chats, Planning and Announcements. I allow
sending only to Planning and review every message. When I ask “Can you
send this to Planning?”, I want a clear answer without creating a request.
When I say “Send it, then close the task”, I want to know when to approve
the message. The task must stay open until Teams confirms the send.

Today both chats can appear alongside the same send tool and
`send_chats: selected`. Trying a send to discover permission could publish
a real message if I have enabled **Skip individual approvals**.

## What the user should experience

| Request or event | Expected assistant behavior |
|---|---|
| “Can you send to Planning?” | “Yes. I can submit a message for your approval.” No write or proposal. |
| “Send it to Planning.” | Submit once. On `pending_review`, say “The message is waiting in Teams MCP → Write Approvals. It hasn’t been sent. Please review it before 12:05.” Then wait. |
| “Send it to Announcements.” | “I can read this chat, but sending is disabled. There’s no approval request for this attempt. You can enable Send under Teams MCP → Permissions → Chats.” Stop here. |
| Sending is permitted without review | Submit once on an explicit request. Report what actually happened. |
| Teams confirms the send | Report success and continue any requested steps that depend on the send. |
| Confirmation takes too long | “I couldn’t confirm whether Teams received the message. I left the task open and kept the operation ID so I can check later.” |

Adapt these examples to the user's language and local time. Use the
**Channels** path for a channel. The server supplies structured results,
tool descriptions and instructions. The MCP client controls narration
and follow-up calls. Tell the user when action is needed and when the
outcome changes. Stay quiet on repeated checks with no change.

## MCP contract

Apply the same contract over live stdio and Streamable HTTP. Cover
`write_message`, `post_to_channel` and `reply_to_message`, including
supported mentions, images, quotes and channel thread addresses. Keep
the existing input rules and send each reply to its exact target.

### Can I send here?

Return a required `sending_policy` on each `list_chats.chats[]` and
`list_channels.channels[]` entry and at the top level of `get_conversation`,
including its `check_self_only` result. With a known ID, a single
`get_conversation` call answers a permission question. Deriving the policy
from local settings adds no Teams request and creates no operation.

| Local permissions for this readable destination | `sending_policy` | What the assistant can do |
|---|---|---|
| Send off, regardless of the global exception | `blocked` | Explain the restriction. Approval cannot grant access. |
| Send on, individual review required | `approval_required` | Submit a message for owner review. |
| Send on, global review exception enabled | `direct` | Submit a message that may go out immediately. |

Example excerpt from `list_chats` using synthetic IDs

```json
{
  "chats": [
    {"id": "19:planning@thread.v2", "title": "Planning", "sending_policy": "approval_required"},
    {"id": "19:announcements@thread.v2", "title": "Announcements", "sending_policy": "blocked"}
  ]
}
```

Apply continuous read access first. Compute the current policy when
releasing each permitted result, including buffered pages. A grant change
cannot add conversations to a read already in progress. Keep inaccessible
targets and the owner's private picker hidden.

Document the enum in the result schemas and read descriptions. Preserve
the existing `operations` read shortcuts, `session_status` summaries and
tool discovery rules. None establishes send access to an individual
destination. A readable conversation still reports `blocked` when the
send tool is hidden. A policy check describes a new request at that
moment. Recheck access, identity and target at submission and dispatch.

### Send a message

Explain in the server instructions and each send tool description that
`approval_required` permits submission. An explicit send with a known
target needs no preliminary lookup or extra confirmation in chat. If
the current policy already says `blocked`, explain it and stop.
Never use a write to test permission, switch tools to bypass a block,
or turn a failed reply into a new post.

**Waiting for the owner.** Return the operation immediately. A pending
result from the send, an identical retry or `get_operation` includes the
following fields. Only a pending message carries the review instructions.
Retain the operation ID and use the deadline supplied by the server.

```json
{
  "operation_id": "00000000000040008000000000000017",
  "tool": "write_message",
  "conversation_id": "19:planning@thread.v2",
  "state": "pending_review",
  "created_at": "2026-12-24T12:00:00Z",
  "review_before": "2026-12-24T12:05:00Z",
  "review_location": "Teams MCP → Write Approvals",
  "next_action": "wait_for_owner_approval",
  "message_id": null,
  "cache_pending": false,
  "deduplicated_until": "2026-12-31T12:00:00Z"
}
```

**Blocked before submission.** If the destination is within read scope
and the local Send check prevents this call from creating an operation,
return this structured tool error. There is no new operation ID, proposal
or remote write.

```json
{
  "code": "access_denied",
  "session_lost": false,
  "reason": "sending_not_allowed",
  "operation_created": false,
  "next_action": "check_send_permissions"
}
```

Only the check that established this local block can add those details.
Preserve ordinary errors for an unreadable target, session loss, a Teams
denial or a status lookup that loses access. A Teams refusal after submission
can return `state: failed` with `error: access_denied`. A missing reply or
a blocked retry says nothing about an earlier attempt with the same key.

### Wait for the same operation

Add optional `wait_seconds` to the existing read-only `get_operation` tool.
Omitting it keeps the current lookup. Accept whole seconds from 1 through
30. Reject invalid values before starting a wait.

```json
{"operation_id": "00000000000040008000000000000017", "wait_seconds": 30}
```

For `pending_review`, `queued` or `executing`, wait locally for a change
or the end of the call. Return a known outcome without adding a delay.
Never hold the Teams browser lock while waiting for a change. Recheck
identity and continued access before returning an operation. Concurrent
clients may follow the same ID with independent call limits and cancellation.

| Limit | Starts at | What happens when it runs out |
|---|---|---|
| 5 minutes to start sending | Operation creation | Expire a message still pending or queued, release its proposal and refuse late approval. The menu and `review_before` share this deadline. |
| 5 minutes to confirm | First transition to `executing` | Stop automatic waiting if the outcome is still unconfirmed. Keep the ID for a later lookup. Leave the actual write and journal state alone. |
| Up to 30 seconds per call | Each timed `get_operation` | Return the latest verified state, even if unchanged. If verification cannot finish in time, return a timeout without disclosing unverified data. |

Approval queues a message. Dispatch must start **before** the review
deadline, including for automatic sends. Once started, it can finish
later. The server records when dispatch starts, even if the client first
observes it later. Bound each call by the time left in the current phase,
including browser lock contention and verification. No retry, policy edit,
new client or status check restarts either period. Automatic waiting ends
within **10 minutes of creation**.

For example, a message created at 12:00 that starts sending at 12:04:58
can succeed at 12:05:04. Its confirmation cutoff is 12:09:58. A send
starting at 12:00:10 has a cutoff of 12:05:10.

**When a wait ends.** Prefer a verified outcome, including `expired` if
dispatch never started in time. When the confirmation period ends, stop
waiting even if the last verified state was `executing`. Distinguish the
two time limits in the structured tool error.

| `code` | `reason` | Client action |
|---|---|---|
| `request_timeout` | `wait_timeout` | Verification ran out of time for this call. Check the same ID again while time remains. |
| `request_timeout` | `confirmation_timeout` | The overall limit has elapsed. Tell the user the outcome is unconfirmed, stop dependent work and retain the ID for a later ordinary lookup. |

These errors carry `session_lost: false` and no operation data. Preserve
actual session, access and provider errors. A timeout alone cannot
establish that a message failed, expired or was delivered. Neither a
timeout nor cancellation changes the operation or authorizes another send.
The usual shutdown, session loss, revocation and restart rules still apply.

| Operation state | Next step |
|---|---|
| `pending_review` | Prompt once, then wait using the operation ID. Only the owner can decide in the menu. |
| `queued`, `executing` | Keep waiting within the limits. Hold dependent steps. |
| `succeeded` | Teams acknowledged the send. Continue dependent work. With `cache_pending: true`, refresh before a step that needs the latest message version. |
| `rejected`, `expired`, `failed` | Explain the outcome and stop dependent work. |
| `unknown` | Use existing read-only reconciliation for the same ID. If still uncertain, report it and stop. Never resend automatically. |

### Scope and compatibility

Keep the existing owner controls, grants, recipient checks, Teams payloads
and seven-day deduplication rules. Keep proposed content and approval
proofs private. Other actions retain their deadlines, including earlier
scheduled delivery limits. The demo remains read-only.

Forwarding, file uploads, scheduling, other writes, written feedback,
automatic revisions and background monitoring are outside this change.
An explicit “only send after my approval” needs the guarantee in
[#28](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/28).
An ordinary send cannot guarantee that condition. Keep permission management
in [#12](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/12).

## Acceptance criteria and synthetic tests

Use isolated profiles, simulated Teams responses, the MCP router and the
private owner channel. Control time in tests. Count simulated sends and
check receipts, queue entries and tool schemas. Exercise the client
guidance with a scripted conversation and a dependent task.

- [ ] Read Planning and Announcements with Send only for Planning. Lists and exact reads agree for chats and channels. Flip the global exception. Only Planning switches to `direct`. Asking about permission creates zero proposals and zero sends.
- [ ] Change Send and review settings between pages without changing the tool list. The next page shows current policy. Revoke and restore read access mid-read. The old page cannot reveal that conversation.
- [ ] Submit a chat, channel post and reply separately, including a supported image and mention. Each returns the pending fields immediately, exposes no message body or proof and produces zero sends before approval. Closing the preview leaves the proposal pending.
- [ ] Approve once. Observe exactly one send to the intended destination and continue the dependent task only after `succeeded`. Repeat with direct sending. Verify a failed reply never creates a root post.
- [ ] Remove all Send grants and check that readable destinations still report `blocked`. With the tool available for another destination, deny Send after a positive policy check. A call to the newly blocked target yields the specific local error and zero sends. An unreadable target, a provider 403 and a denial after dispatch never get that explanation.
- [ ] Decline a pending proposal and verify `rejected`. Separately revoke access, change recipients or reach the five-minute boundary while queued. No send occurs. Regranting access and an identical retry cannot revive expired work. Reusing the key with changed arguments still conflicts when authorized.
- [ ] Enable automatic sending during review. The pending message keeps its deadline. Restore review before an automatic send starts. The operation must await approval without gaining more time.
- [ ] Test both timing examples, a late approval and a stalled browser lookup. Check again on `wait_timeout` without extending the limits. Stop on `confirmation_timeout`. A later ordinary lookup can still confirm a delayed success with exactly one send.
- [ ] Check omitted, 1, 30 and invalid `wait_seconds` values. Wake early on a decision. Cancel one of two HTTP waiters. The other can finish, the menu remains usable and a concurrent ordinary lookup keeps its existing behavior. Exercise the equivalent flow over stdio.
- [ ] Simulate session loss and a lost acknowledgement. Preserve error and recovery semantics. No unverified data, duplicate submission, premature success, repeated reminder or dependent action while the outcome is uncertain.
- [ ] Verify non-message deadlines and demo write rejection. Update the server guide, tool descriptions and schemas together. Check the examples using synthetic data.
