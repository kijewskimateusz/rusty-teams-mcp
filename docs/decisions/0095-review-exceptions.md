---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0095 — Choose which Teams actions can skip individual approval

See the [local plan for #36](../../ISSUE-36.md) for acceptance tests and
[ADR 0097](0097-write-policies.md) for how clients can check the effect
of these choices on each action.

## Context

The [global review exception](../../GLOSSARY.md#writes-and-delivery)
lets every client perform every permitted write without asking. The owner in
[#36](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/36)
wants to automate adding reactions while still reviewing messages.
One choice per grant would tie adding a reaction to removing one. One
choice per tool would let clients submit the same reply under two rules.

## Decision

Require review by default. Replace the global switch with a list of
[review exceptions](../../GLOSSARY.md#writes-and-delivery) for one profile.
Only the verified owner can change the list in the macOS menu. All
clients share the choices wherever they have the required access.
Rust still checks every grant and destination. An
[explicit request for approval](0087-explicit-message-review.md) keeps
a message in review even if its group is selected. This also applies
to a [revision requested on decline](0091-review-feedback.md).

### Action groups

Split ordinary sends into three choices and reactions into two. For
other writes, keep one choice per write permission. Each row below is
one action group. The [upgrade rule](0096-review-exception-migration.md)
uses these 18 groups.

| Review choice | Write permission | Requests covered |
|---|---|---|
| New chat messages | `send` | `write_message` without a reply target |
| New channel posts | `send` | `post_to_channel` |
| Chat and channel replies | `send` | `reply_to_message` and `write_message` with a reply target |
| Add reactions | `react` | `add_reaction` |
| Remove reactions | `react` | `remove_reaction` |
| Edit messages | `edit` | `edit_message` |
| Delete messages | `delete` | `delete_message` |
| Restore messages | `restore` | `restore_message` |
| Forward messages | `forward` | `forward_messages` |
| Post files | `upload` | `upload_file` |
| Save and unsave | `save` | `save_message`, `unsave_message` |
| Pin and unpin | `pin` | `pin_message`, `unpin_message` |
| Follow and unfollow threads | `follow` | `follow_thread`, `unfollow_thread` |
| Mark read and unread | `read_state` | `mark_read`, `mark_unread` |
| Mark Activity alerts read | `notification` | `mark_notification_read` for conversation and general alerts |
| Manage scheduled messages | `schedule` | `schedule_message`, `update_scheduled`, `cancel_scheduled` |
| Change channel notifications | `channel_notifications` | `set_channel_notifications` |
| Create chats | `create_chat` | `create_chat` |

For ordinary sends, a reply target includes a channel's root post as
well as a reply within the thread. Forwards, file uploads and scheduled
messages use their own rules even when they publish a message or target
a thread. Forwarding, uploading and creating or updating a schedule
still require send access at the destination. Cancelling a schedule
still works with the management grant and read access alone.

A new action assigned to an existing group inherits the group's choice.
A new group starts with individual review. Adding another way to request
an existing action leaves its group unchanged.

### Owner controls

Put the switches in an expandable section of **Permissions**. Describe
what each group covers. The verified owner can select a group before
granting access. Show the selection as inactive while the profile lacks
the required grants.

Apply each toggle immediately without a second prompt. Offer one action
to clear all exceptions. Keep [owner edits](0062-menu-permissions.md)
private and check the revision on every change. If an edit fails or the
revision is stale, show the error and reload the saved choices once
verified. Leave [Write Approvals](0079-choose-a-proposal.md) for individual
proposals.

Show a warning beside a grant or scope control before the owner uses
it to enable automatic writes. Name the affected actions. For example,
granting React may let every client add reactions immediately while
removal still requires approval. Apply the edit without another prompt.

### When access changes

Compare the actions permitted by local grants before and after each
edit. If a group had at least one permitted action anywhere in the
profile and now has none, clear its exception in the same edit.
Use local permissions alone. An empty chat or an absence of scheduled
drafts does not change the owner's choices.

- Removing React from one of two chats keeps both reaction choices.
  Removing it from the second clears both. Granting it again starts
  with individual review.
- Removing the last chat sending destination clears the new chat message
  exception. Keep the reply exception if a channel still permits sending.
- Forward and Send must overlap at a destination. Losing the last
  overlap clears the forwarding exception even if a Forward grant
  remains. The same applies to file uploads. The scheduling exception
  survives loss of Send wherever cancellation remains permitted.

An exception selected in advance survives unrelated edits while its
group remains inactive. When the profile goes from some permitted
writes to none, clear the entire list, including inactive choices.
Removing the connection or confirming an identity mismatch also clears
the list.

### Changes during a request

Apply the [existing queue rules](../../crates/teams-mcp/README.md#change-or-revoke-approval-rules)
to the affected group only. Enabling an exception applies to new requests.
It cannot promote a proposal already awaiting review. Removing an
exception restores review for automatic writes still being prepared or
queued for dispatch, even if the owner immediately enables it again.
Apply the [existing deadlines](0094-write-deadlines.md). An unexpired
automatic write returning to review has five minutes from its original
creation. Approval starts a new 30-second dispatch window. Preserve
scheduled delivery cutoffs, valid one-use approvals and operation IDs.
A review change alone leaves writes already executing undisturbed.

Revoking required access still blocks submission or expires an unsent
operation. Restoring access cannot revive it. During deduplication, an
authorized identical retry from either client returns the existing
operation. Switching reply tools with the same key still conflicts
even though both tools use the same review choice.

## Consequences

Choosing read state covers both directions where supported. The menu
shows the actions in each group. An exception can also cover a future
addition to that group.

The [sending policy](0074-message-sending-policy.md) for a new message
can now differ from the policy for a reply in the same conversation.
The [operation's own state](0080-pending-review-guidance.md) still tells
the assistant whether a submitted change needs a decision.
