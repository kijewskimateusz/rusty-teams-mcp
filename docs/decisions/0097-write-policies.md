---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0097 — Report the write policy for each action

## Context

The [owner's review choices](0095-review-exceptions.md) apply across
clients. Grants can vary by destination and by action within a group.
In a chat with schedule management but no send access, a client can
cancel a scheduled message even though it cannot create or edit one.
Trying a write to find out could change the account. A single value for
both new messages and replies can also lead an assistant to promise
review for a reply that will go out immediately.

## Decision

Replace `sending_policy` on conversations and `skip_review` in
`session_status` with a required `write_policies` object. Each entry
reports the [write policy](../../GLOSSARY.md#identity-and-access)
for one action in the scope of the read. Keep the three
[sending outcomes](0074-message-sending-policy.md) for applicable actions
and distinguish an unsupported destination from missing access.

| Outcome | Meaning |
|---|---|
| `unsupported` | This action does not apply to this kind of destination, even with full access. |
| `blocked` | Required local access is missing. Individual approval cannot grant it. |
| `approval_required` | The client can submit a proposal for the owner's decision. |
| `direct` | The client can submit the action without individual approval. |

Check support first, then grants, then the group's exception. For
example, marking a channel unread is `unsupported`. In a readable chat
without a read-state grant, the same action is `blocked` regardless of
the owner's exception. Keep saved choices and inactive exceptions private.
Retain the grant and access summaries in `session_status`, including
`write` for whether the profile permits any write.

### Keys by read

| Read | Entries in `write_policies` |
|---|---|
| `list_chats` | `new_chat_message` and `reply` on each chat |
| `list_channels` | `new_channel_post` and `reply` on each channel |
| `get_conversation` | All 23 conversation actions, including unsupported ones. Here `mark_notification_read` covers alerts linked to this conversation. |
| `session_status` | `create_chat` and `mark_notification_read` for general Activity alerts |

Use `reply` for both `reply_to_message` and `write_message` with
`reply_to_message_id`. Use `new_chat_message` for an ordinary chat send
without a target and `new_channel_post` for a new thread. Other actions use their
[request names](0095-review-exceptions.md#action-groups), one key per
action even when several share a switch.

Keep the existing read boundary. Apply continuous read access first,
then compute policies when returning the result, including buffered
pages and `check_self_only`. Computing the policies requires no extra
Teams requests. A policy check creates no proposal. Changing review
choices alone leaves the advertised tools unchanged.

### Example for a chat

The owner grants Send, React, Read State and Delete in the Planning chat
and chooses exceptions for replies, adding reactions and changing read
state. The following excerpts show only the `write_policies` field.
The `list_chats` entry distinguishes a reply from a new message.

```json
{
  "write_policies": {
    "new_chat_message": "approval_required",
    "reply": "direct"
  }
}
```

For the same chat, `get_conversation` shows which reaction needs review.
Both read-state actions share one exception. Channel-only actions are
unsupported even if the owner grants access in a channel.

```json
{
  "write_policies": {
    "new_chat_message": "approval_required",
    "new_channel_post": "unsupported",
    "reply": "direct",
    "add_reaction": "direct",
    "remove_reaction": "approval_required",
    "edit_message": "blocked",
    "delete_message": "approval_required",
    "restore_message": "blocked",
    "forward_messages": "blocked",
    "upload_file": "blocked",
    "save_message": "blocked",
    "unsave_message": "blocked",
    "pin_message": "blocked",
    "unpin_message": "blocked",
    "follow_thread": "unsupported",
    "unfollow_thread": "unsupported",
    "mark_read": "direct",
    "mark_unread": "direct",
    "mark_notification_read": "blocked",
    "schedule_message": "blocked",
    "update_scheduled": "blocked",
    "cancel_scheduled": "blocked",
    "set_channel_notifications": "unsupported"
  }
}
```

## Consequences

In a chat with schedule management and its exception but no send access,
cancellation is `direct` and creation and updates are `blocked`. The policy
for forwarding describes the destination. The server also checks read
access to the source when the client requests a forward. Every write
still needs a valid target, verified account and applicable permissions.

Clients reading either removed field must update. The
[read-only check](../../scripts/check-teams-mcp-reads.py) must verify
effective restrictions without depending on private owner choices.

Use a read to answer a permission question. Never probe with a write.
The policy gives the default for a new request. An
[explicit requirement for approval](0087-explicit-message-review.md)
still applies when the policy is `direct`. A blocked send stays blocked.
An explicit request to [send a message](0074-message-sending-policy.md)
requires no preliminary lookup. Settings can change after a read.
For a submitted operation, use its [actual state](0080-pending-review-guidance.md)
and follow its operation ID. A later policy lookup cannot establish
whether a message was sent or an approval is still pending.
