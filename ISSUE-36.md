# Choose which Teams actions can run without individual approval

Local specification for [#36](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/36).
See [the menu guide](crates/teams-mcp/README.md#change-or-revoke-approval-rules)
for the owner controls and [write policies](crates/teams-mcp/README.md#can-i-send-a-message)
for the MCP response format.

## What the owner can do

I want my assistants to add reactions and mark chats as read while I
still review new messages, replies, reaction removals and deletions.
One choice should apply to every client using this profile.

Start with a verified profile. Review is on by default for every action.
In the macOS menu, expand the review exceptions in **Permissions**.
Choose **Add reactions** and **Mark read and unread**. The second choice
also covers marking a chat unread. Leave all other switches off. Each
change takes effect as soon as the private helper saves it. One action
clears all exceptions, including inactive ones. **Write Approvals**
continues to show individual proposals.

| What the owner changes | What the owner sees |
|---|---|
| Select Add reactions before granting React anywhere | The choice is on but inactive. Clients still cannot react. |
| Grant React in Planning | Before the edit, the menu warns that every client will be able to add reactions in Planning without approval. No second prompt appears. |
| Grant React in Operations too | The same warning applies there. Clients can now add reactions in both chats. Removal still needs approval. |
| Remove React in Planning | React is blocked there. Operations keeps the exception. |
| Remove React in Operations | Both reaction choices are off. Granting React again requires review for both actions. |

See [ADR 0095](docs/decisions/0095-review-exceptions.md#action-groups)
for all 18 groups, their required permissions and the rules for changes
during a request. Only ordinary sends and reactions split a permission
into multiple choices. A reply to a channel post and a reply within the
thread follow the same rule as a chat reply.

## Upgrade and client compatibility

- [Profile migration](docs/decisions/0096-review-exception-migration.md)
  preserves every grant and scope. An enabled global switch selects the
  fixed set of 18 groups, including inactive ones. A disabled switch,
  a profile predating the switch and a fresh profile all start with no
  exceptions. A saved empty list stays empty after restart.
- The upgrade criterion in #36 applies to **grants and groups**. An
  upgrade never enables another grant or selects a new group. A new
  action added to a selected group can run immediately if existing
  permissions allow it. There is no upgrade notice or confirmation.
  The warning when the owner grants access still applies.
- The [MCP response change](docs/decisions/0097-write-policies.md) breaks
  clients that rely on `sending_policy` or `session_status.skip_review`.
  Read `write_policies` for the intended action. Chat and channel lists
  distinguish a new message or post from a reply. Conversation details
  include all 23 conversation actions. Session status covers chat
  creation and general Activity alerts. Clients see effective policies
  without learning which blocked actions the owner selected in advance.

Keep the [owner and grant boundaries from #12](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/12).
[Issue #20](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/20)
covers how the owner reviews pending proposals.
[Issue #28](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/28)
covers requesting review for a single message. An explicit request
still overrides the group's exception, including a [revision requested
on decline](ISSUE-39.md). The [review, dispatch and confirmation
deadlines](ISSUE-38.md) apply to every group. This change adds no Teams
requests or owner controls to MCP.

## Implementation order

1. **Classify the requested action in Rust.** Use the
   [request scope](crates/teams-mcp/src/operations.rs), including the
   reply target, to identify the action. Share the
   [action catalog](crates/teams-mcp/src/policy/writes.rs) between policy
   reads, submission and dispatch. Preserve the tool and arguments used
   for retry detection.
2. **Persist choices and enforce them on pending work.** Migrate the
   [profile](crates/teams-mcp/src/profile.rs) once. Save grant changes
   and any required resets together in the
   [permission editor](crates/teams-mcp/src/manager/permissions.rs).
   Recheck [queued work](crates/teams-mcp/src/manager/journal.rs) and
   [dispatch](crates/teams-mcp/src/manager/dispatch.rs) by action group.
   Keep the [identity checks](crates/teams-mcp/src/manager.rs).
3. **Connect the menu.** Update the [private helper](crates/teams-mcp/src/control.rs),
   [Permissions](macos/Permissions.swift) and
   [conversation picker](macos/ConversationPicker.swift). Replace the
   global confirmation with immediate edits and warnings beside the
   relevant grant and scope controls.
4. **Update MCP responses and examples together.** Cover
   [session status](crates/teams-mcp/src/manager.rs),
   [returned pages](crates/teams-mcp/src/requests/paging.rs),
   [schemas, tool descriptions and instructions](crates/teams-mcp/src/tools.rs)
   and the [read-only check](scripts/check-teams-mcp-reads.py).
   Update the [quick start](README.md), [bundled guide](crates/teams-mcp/README.md)
   and [upgrade instructions](RELEASE-PLAN.md) with the implementation.

## Acceptance criteria and synthetic tests

Use an isolated profile, the macOS menu and its private Rust helper,
two HTTP clients and simulated Teams responses. Count mutations separately
from reads. Use a fresh idempotency key for each distinct operation
except when deliberately testing a conflict.

### Owner choices and migration

- [x] With HTTP stopped, a verified owner can select an inactive group,
  restart, edit read access and keep the selection. A stale revision or
  unverified session cannot change it. Reload saved values after a failed
  edit once verified. Neither client can edit grants, exceptions or approvals.
- [x] Run the Planning and Operations example above. Also select both
  reaction choices and remove the last React grant while Send remains.
  Both choices clear. Losing the final permitted write clears even
  unrelated inactive choices. Confirmed identity mismatch and connection
  removal clear the list. A second installation keeps its own choices.
- [x] In two readable chats, grant Send, Forward, Upload and Schedule in
  A and only Send in B. Enable exceptions for forwarding, uploads and
  scheduling. Remove Send in A. Forward and Upload lose their exceptions
  despite retained grants. Schedule keeps its exception because cancellation
  works in A. Warn before restoring Send if it enables automatic scheduling.
- [x] Upgrade with the switch on and off, with no grants, and from a
  valid profile predating the switch, including legacy direct sending.
  Compare exact scopes, including selections larger than 100 and
  additional action grants. Reject malformed or ambiguous profiles.
  Test a fresh profile and restart after clearing all exceptions.
  Simulate a skipped release with a new group and a new action in an
  original group. Only the latter inherits an existing exception.

### What clients can learn

- [x] Check the [four read responses](docs/decisions/0097-write-policies.md)
  against their schemas. Check that the old fields and private choices
  are absent. Verify both reply paths, channel-only actions in
  a chat, `mark_unread` in a channel, scheduling in personal notes and
  different access to linked and general Activity alerts. A policy lookup
  creates zero proposals and adds zero Teams calls.
- [x] Change settings while a read is in flight and between pages.
  Recheck continuous read access and return current policies, including
  with `check_self_only`. Changing only exceptions leaves the tool list
  unchanged and emits no `notifications/tools/list_changed`.

### What reaches Teams

- [x] Select Add reactions without granting React. Both clients see
  `blocked` in two readable chats. An attempted reaction creates zero
  proposals and zero mutations. Grant React in one chat. Both clients
  now see `direct` there and `blocked` in the other chat.
- [x] Grant Send, React, Read State and Delete in Planning. Use the two
  initial exceptions. Adding a reaction and marking read each produce
  one mutation. Removing a reaction, sending a new message, replying and
  deleting each produce zero while pending. Approve one and reject another.
  Only the approved operation produces a mutation.
- [x] Enable replies alone. With send access in both destinations, test
  `reply_to_message` and `write_message` with `reply_to_message_id` in a
  chat and a channel, including a root and a nested target. Each valid
  fresh reply goes out once. New messages and posts still wait. Check
  independent switches for new chat messages and channel posts. Enable
  new chat messages and replies, then remove the final chat Send grant.
  The new chat message exception clears while the reply exception
  survives through the channel.
- [x] Enable a group with a pending proposal. It still reports
  `pending_review` with its original ID, review location, deadline and
  `wait_for_owner_approval`. Disable and immediately re-enable a group
  during preparation and while queued. Only its automatic, unsent work
  returns to review if still unexpired. Count review time from original
  creation. Preserve unrelated work, valid manual approvals, their
  dispatch deadlines and writes already executing.
- [x] Revoke a required grant before reservation and again in a separate
  test after queuing. The first request fails and the queued operation
  expires. Restoring access causes zero mutations.
- [x] Client A submits a reply. Client B retries the same request while
  pending, after approval and after restart within the seven-day
  deduplication period. With access intact, both clients see one operation
  ID and the simulated service receives one send in total. Changing the
  exception between attempts has no effect on that count. Reusing the key
  with the other reply tool conflicts. Never resend an unknown outcome.

### Verification

The [mixed write scenario](crates/teams-mcp/src/browser_session/changes/review.rs)
counts simulated changes before and after the owner decides. The
[HTTP tests](crates/teams-mcp/src/browser_session/changes/sending.rs)
cover both reply paths, changes during a request and retries after a
restart. The [migration tests](crates/teams-mcp/src/browser_session/menu.rs)
check the original groups and exact scopes. The
[profile tests](crates/teams-mcp/tests/permissions.rs) reject conflicting
settings.

Two additional checks ran in temporary copies of the server. In one,
two clients followed the same reaction rules across two chats while
a second installation kept its own choices. In the skipped-release
check, an old profile with React and the global switch enabled returned
`direct` for a new action in Add reactions and `approval_required` for
an action in a new group using the same permission.

Start with the [focused offline checks](docs/agents/domain.md#test-the-behavior),
including [simulated writes](crates/teams-mcp/src/browser_session/changes.rs),
[concurrent clients](crates/teams-mcp/src/browser_session/menu.rs) and
[menu tests](macos/Tests/MenuTests.swift). Run `task test` on Apple Silicon
for the complete native suite.
