---
status: proposed
date: 2026-12-25
superseded-by:
---

# ADR 0082 — Bind message approval to the conversation and authored content

## Context

The [dispatch check](../../crates/teams-mcp/src/manager/dispatch.rs)
compares the entire proposal with a fresh read. A new group member or
an edit to the message being answered can stop an approved reply.
The original [issue #20](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/20)
asks for a fixed audience. The owner wants to send to a Teams conversation
whose membership and earlier messages can change.

## Decision

For the [three ordinary sends](0074-message-sending-policy.md), apply
the [content and destination check](0075-wait-for-operation.md) to the
chosen chat or channel, the message address for a reply and the content
supplied by the assistant. Preserve the subject, text, explicit mentions
and embedded images. Verify the same account, organization, grants and
destination at dispatch. A change to group chat or channel membership
alone does not invalidate the request. A one-to-one chat must still have
the reviewed recipients.

Show the original message as context in the preview. For a chat reply
or a reply to another reply in a channel, build the
[Teams quote](../../crates/core/src/teams_quote.rs) from the message read
when [preparing the outgoing message](../../crates/teams-mcp/src/requests/changes/send.rs).
Use the existing thread address for a reply to a channel's root post.
An edit to the original alone does not require another decision. The
assistant judges whether the reply still makes sense. The server does
not monitor later edits or resubmit a reply.

Keep the [dispatch safeguards](0048-mcp-reviewed-writes.md) for missing
or ambiguous targets, unavailable quotes and invalid mentions. Keep
the existing checks for other actions, including edits, deletions,
restorations, forwards, scheduled messages and file sharing.

## Consequences

People who joined during review may see the message. If the original
changes from Wednesday to Friday before the server prepares the reply,
the quote can say Friday while the owner's approved reply stays the same.
The server can enforce the address and authored content, but only the
assistant and owner can judge the meaning of that exchange.
