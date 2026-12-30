# Give my assistant feedback when I approve or decline a Teams change

Scope for [#39](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/39).
This extends [Write Approvals](ISSUE-20.md) and
[operation status checks](docs/decisions/0075-wait-for-operation.md).
The proposed design covers [review decisions](docs/decisions/0091-review-feedback.md),
[private access](docs/decisions/0092-feedback-access.md) and
[receipt confirmation](docs/decisions/0093-feedback-receipt.md).

## User need

I can tell the assistant what to do next while I review a Teams change.
I can see whether it received my comment even after the last proposal
leaves the queue.

- I decline a reply with “Please shorten this to two sentences.” The
  original stays unsent. One shorter reply to the same message appears
  for my approval, even if I have since enabled automatic sending.
- I approve a channel post with “Once this is posted, propose pinning it.”
  Teams gets the post exactly as reviewed. Once the assistant has the
  confirmed address, it requests a separate pin under my current settings.

## Acceptance criteria

### Write Approvals

- [ ] Every expanded preview offers **Add feedback**. Both decisions work
  with the field closed or blank. Opening it explains that the assistant
  has five minutes to retrieve the comment and that it stays out of Teams.
- [ ] **Enter** in the field activates the visible confirmation button,
  including **Delete**. The hint names the action, such as **Enter to
  send reply**. Only **Decline** rejects the proposal with the comment.
  Holding Enter, committing composed text or changing selection cannot
  accidentally decide another proposal.
- [ ] Whitespace alone means no feedback. Above 500 characters, show the
  count and let me correct or clear the text before either decision.
  Never truncate it or consume the approval proof on a validation error.
- [ ] Switching from A to B and back restores A's visible draft. Keep
  drafts in memory by operation ID. Remove each when its proposal leaves
  the queue. Leaving Write Approvals or losing verification clears them all.
- [ ] Show one status for the latest nonempty comment, including on
  reopening with an empty queue. **Receipt unconfirmed** changes to
  **Received** only after the assistant acknowledges that comment.
  Show no text or history in the receipt. Leave the menu indicator,
  pending count and warnings about unconfirmed decisions unchanged.
- [ ] Five minutes after recording the decision, remove its text, key,
  receipt code and status, even during a stalled refresh. Reads and
  acknowledgements leave the deadline unchanged. A blank decision or
  late acknowledgement for A cannot replace a newer comment on B.
  Removing B never brings A back into view.

### Assistant behavior

- [ ] The requesting assistant can check the same operation across a
  reconnect or a decision between checks. A second authorized caller
  with only the ID sees the manual decision, even without a comment.
  It cannot tell whether the owner left feedback.
- [ ] Approval lets the reviewed change proceed intact. Decline prevents
  its execution. Neither decision puts the comment in Teams.
- [ ] The assistant acknowledges each comment before acting or stopping,
  including after rejection. A receipt confirms only that the assistant
  obtained the comment. The owner can keep reviewing other proposals.
- [ ] After a decline, “too long”, “too formal”, “shorten it” and “shorten
  it and send” each request one revised proposal for review. “Don't send”
  or no feedback ends the task. For “not like that”, ask for clarification
  in the assistant conversation before submitting anything.
- [ ] After approval, “shorten it” triggers no edit, second send or question.
  An explicit request to edit after publication requires confirmed success
  and a separate edit with the current version and permissions.
- [ ] Both “pin it” and “propose pinning it” request one `pin_message`
  after `post_to_channel` succeeds. Use the confirmed `conversation_id`
  and root post with `thread_root_id == message_id`. Check read and pin
  access. The pin can run immediately if the current policy permits it.
- [ ] Approval alone never establishes delivery. Follow the same ID while
  queued or executing. On timeout or `unknown`, use the existing
  [recovery rules](docs/decisions/0080-pending-review-guidance.md).
  No dependent write may run without confirmed success. Never resend
  to check the outcome.
- [ ] Each new intent gets a fresh idempotency key and operation ID.
  The assistant remembers which follow-up it requested for each decision
  and reuses the same key on retries. Repeated reads create no new intent.
  The server deduplicates requests by key. It never interprets feedback
  or initiates a follow-up.

## MCP and owner contract

Accept the owner's decision and one-use proof only on the private menu channel.
Add optional `feedback` to the decision for the selected operation.
Count up to 500 Unicode scalars in both Swift (`unicodeScalars.count`)
and Rust (`chars().count()`). Validate the whole input before recording
the decision. Keep this field separate
from [`forward_messages.comment`](crates/teams-mcp/src/requests/changes/transfer.rs),
which goes to Teams.

| Exchange | Fields and behavior |
|---|---|
| First write response requiring review | Return an opaque random `feedback_key` for this operation, including when an automatic write falls back to review and the owner decides before the response. An identical retry returns ordinary status only. Losing the first response loses the key. |
| Ordinary operation result | Include `review_decision` as `approved` or `declined` once recorded. Keep `state` independent. A decline yields `rejected`. An approved write can still expire or fail. Omit the decision for automatic writes, expiry before review and older records without a decision. |
| `get_operation` | Accept optional `feedback_key` alongside `operation_id`, with or without `wait_seconds`. A matching key and a live comment add `feedback` and an independent random `receipt_code` to that caller's result. Repeat reads return the same pair, even after acknowledgement. Otherwise return ordinary status. |
| `acknowledge_feedback` | Accept `operation_id` and `receipt_code`. Return `{"acknowledged":true}` for the first valid call and retries during the window. Give the same unavailable result for missing, expired or mismatched receipts. Never echo the code or text. |

Offer the acknowledgement tool wherever `get_operation` is available.
It updates only the local receipt. Both tools require current verification,
the same profile, account and home organization, and access to the
operation's scope. A key, session or operation ID grants no permissions.
Keep existing access errors and timeouts free of private fields.

Persist only the manual decision alongside the existing journal update.
It lasts for the remaining journal lifetime, up to seven days from operation
creation. Publish feedback only after that update succeeds. Discard unused
keys when review ends without feedback. Keep live comments and receipts in
memory, independent of the pending queue. Limit the server to 1,024 live
comments. If full, reject a new comment before consuming the proof. Keep
existing comments until their own deadlines. Schedule expiry locally.
Purge affected entries on revocation and clear all on verification loss,
token rotation, logout or server stop. Restoring access cannot recover them.
Client history or a replay of an earlier response can retain a delivered
copy. An expired code remains unusable.

## Scope and dependencies

“Send immediately” still creates one proposal and waits if review is
required. Without send access there is no proposal. An ordinary automatic
send has no feedback step. Leave automatic approval settings
([#36](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/36))
and operation deadlines
([#38](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/38))
unchanged. Exclude in-place changes to pending proposals and notifications.

Revisions require the [per-message guarantee](docs/decisions/0087-explicit-message-review.md)
from [#28](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/28).
Use `require_approval: true` on
`write_message`, `post_to_channel` or `reply_to_message`. Checking policy
before submitting leaves time for settings to change. If the guarantee is
unavailable, explain why the revision remains unsent. Never retry without it.

## Implementation order

1. Start with a synthetic declined reply. Extend the private
   [decision input](crates/teams-mcp/src/profile.rs) and raise only the
   [decision pipe limit](crates/teams-mcp/src/control.rs) above the current
   1,024 bytes to cover escaped JSON and proof. Record the decision in the
   [journal](crates/teams-mcp/src/manager/journal.rs) and manage private
   data separately through [dispatch](crates/teams-mcp/src/manager/dispatch.rs).
2. Extend [tool arguments](crates/teams-mcp/src/operations.rs) and
   [discovery, schemas and instructions](crates/teams-mcp/src/tools.rs).
   Attach private fields after the final checks for each caller, outside
   the [shared lookup](crates/teams-mcp/src/manager.rs) and journal view.
   Cover [timed waits](crates/teams-mcp/src/manager/operation_wait.rs)
   as well as immediate checks. Add the local acknowledgement.
3. Connect the [preview](macos/ReviewPanel.swift) and
   [drafts](macos/MessageReview.swift) to the [private helper](macos/Status.swift).
   Refresh the receipt after a decision and on the existing local refresh
   while the page is open. The [panel](macos/Panel.swift) needs to handle
   unchanged counts and an empty queue. Use decision order and ignore stale
   updates.
4. Exercise both follow-ups with a scripted client. Update the
   [server guide](crates/teams-mcp/README.md) and assistant instructions
   together, including the review requirement for revisions.

## Synthetic verification

Use an isolated profile, the macOS menu and private Rust helper, two
Streamable HTTP clients, a controlled clock and simulated Teams responses.
Check the actual operation IDs, destinations, payloads and write counts.

| Scenario | Expected observations |
|---|---|
| Decline a reply, then enable automatic sending | Zero original sends. Repeated reads and retries yield one revised proposal. Only its separate approval allows one shorter reply to the original target. |
| Change sending policy or remove access | “Send immediately” still waits under review. Ordinary automatic sends skip feedback. A revision without a review guarantee stays unsent. Missing send access prevents a proposal. |
| Approve a post and request a pin | One unchanged post. Delay success, then confirm the root and allow one pin. Repeat with failed, expired, unknown and timed-out outcomes and verify zero pins while success is unconfirmed. |
| Approve with “shorten it” | One unchanged send, zero edits and no question. Repeat with an explicit edit request and verify a new operation after success. |
| Two similar proposals and concurrent waits on one ID | Try swapped keys, a shared session, stateless access and a reconnect. Only the matching caller receives each comment and code. Check both text and structured MCP output, including identical write retries. |
| Input and selection | Exercise both buttons with absent, blank, 500- and 501-character input, including escaped and non-ASCII text. Switch previews, expire one, hold Enter on Delete and reuse a stale proof. Check the selected ID and untouched neighbors. |
| A then B at the same clock time, then a blank decision | A late acknowledgement of A leaves B unconfirmed. A valid acknowledgement of B survives a stale refresh and reopening. Both comments remain readable individually at 4:59. At 5:00 both disappear and neither code works. |
| Lost responses and retries | Drop the initial write response and verify that a retry returns no key. Reading a comment leaves receipt unconfirmed. A wrong code changes nothing. Retry a valid acknowledgement after losing its response and verify one receipt with the original expiry. |
| Loss of access and recovery | Revoke access during a wait, rotate the token, lose verification and restart in separate runs. No private data returns after recovery. The journal preserves recorded decisions and still reads legacy entries. |
| Privacy and failure paths | Fail the journal update and verify no feedback is released. Check that private text, keys and codes stay out of Teams requests, logs, process arguments, queue summaries, background status and persistent storage. |

Run the [focused offline checks](docs/agents/domain.md#test-the-behavior)
for writes, HTTP, discovery and permissions, then `task test` on Apple Silicon
for the native menu and helper.
