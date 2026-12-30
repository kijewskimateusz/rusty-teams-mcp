---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0091 — Report the owner's review decision separately from the Teams outcome

## Context

An owner can decline a reply and ask the assistant to shorten it, or
approve a post and ask the assistant to propose pinning it once published.
In both cases the assistant needs the [owner's decision and any feedback](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/39).
Inferring the decision from the operation state loses information. An
approved write can expire or fail, and an automatic write can succeed
without an owner decision. The [issue specification](../../ISSUE-39.md)
describes the assistant's role in both examples.

## Decision

In the [selected preview](0079-choose-a-proposal.md) for any write,
**Add feedback** reveals an optional private comment of up to 500 characters.
Keep drafts in memory by operation ID while **Write Approvals** is open.
Restore the visible draft when the owner returns to that proposal. Discard
it when the proposal leaves the queue. Closing the page or losing owner
verification clears all drafts.

Send the comment through the private owner channel together with the
decision for that proposal. While the feedback field has focus, **Enter**
activates the named confirmation button for any action, including
**Delete**. Show the action beside the field, for example **Enter to
send reply**. A held key cannot approve another proposal. To reject
the proposal with feedback, choose **Decline**. Both decisions remain
available without opening the field.

Treat blank input as no comment. Show a validation error for an overlong
comment and let the owner correct it before submitting either decision.
The [helper's input limit](../../crates/teams-mcp/src/control.rs) covers
the entire encoded decision. Allow room for 500 Unicode characters plus
JSON escaping and the private proof.

Report the manual decision separately from the operation state, even
when the owner left the field empty. A write that proceeds automatically
or expires before review has no manual decision. The requesting assistant
can retrieve [private feedback](0092-feedback-access.md) through
[`get_operation`](0075-wait-for-operation.md), including when the owner
decides between checks. Reading the decision never initiates a write.

Show the owner the [receipt status of the latest comment](0093-feedback-receipt.md).
The server can record a decision and Teams can complete the change even
if the assistant never receives the comment. The queue stays available
while the owner waits for confirmation.

The assistant interprets the feedback. Each requested follow-up is a new
operation with its own ID and a fresh idempotency key. Reuse that key for
retries of the same intent. Seeing the same decision again creates no
new intent. Check current grants on every request. For “send immediately”
under a policy that requires approval, submit once for review and wait.
Without send access, there is no proposal.

The comment stays out of the Teams payload. The decision determines
how the assistant interprets it.

| Decision and feedback | Assistant response |
|---|---|
| Decline with “too long”, “shorten it” or “shorten it and send” | Leave the original unsent. Submit one shorter version for individual approval. |
| Decline with “too formal” | A specific correction is sufficient. Submit a less formal version for approval. |
| Decline with “don't send” or no comment | Stop. |
| Decline with an unclear correction such as “not like that” | Ask for clarification in the assistant conversation before creating another proposal. |
| Approve with “shorten it” | The original proceeds unchanged. Do not ask about editing, edit the message or send a second one. |
| Approve with an explicit request to edit after sending | Wait for confirmed success. Request a separate edit under the current permissions, version checks and review policy. |
| Approve a channel post with “propose pinning it” or “pin it” | After confirmed success, request one pin under the current policy. It can take effect immediately if the owner permits automatic pinning. |

A requested revision of a declined chat message, channel post or reply
must enter **Write Approvals** even if the owner has since enabled
automatic sending. Other ordinary sends keep their existing policy.

## Consequences

- This extends [ADR 0087](0087-explicit-message-review.md). In addition
  to explicit requests for review, the assistant uses `require_approval: true`
  for revisions requested on decline. The new proposal needs a fresh key
  and follows the existing access and retry rules. A prior
  [policy check](0074-message-sending-policy.md) cannot guarantee review.
  If the option is unavailable, explain the limitation and keep the
  revision unsent. Never retry without the requirement.
- For dependent work wait for `succeeded` and use the confirmed message
  address. A [channel pin](0051-mcp-saved-pins-and-follow.md) requires
  a root post and its own grant. If the original write fails, expires
  or remains uncertain, stop dependent work under
  [ADR 0080](0080-pending-review-guidance.md).
- The server can recognize retries with the same key. The assistant must
  recognize a follow-up it already requested across repeated status checks.
