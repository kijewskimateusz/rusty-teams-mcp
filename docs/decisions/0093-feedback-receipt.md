---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0093 — Show the assistant's acknowledgement of the latest comment

## Context

The [owner's decision](0079-choose-a-proposal.md) can be recorded even
when the assistant disconnects. The server can also prepare a response
that never reaches the client. The owner wants to check whether the
assistant received the comment without keeping a history of past reviews.

## Decision

Include a random `receipt_code` only with the [private comment](0092-feedback-access.md)
in a verified `get_operation` result. The assistant already holds the
feedback key before seeing the comment, so returning that key would
prove nothing about receipt.

On receiving the comment, the assistant calls `acknowledge_feedback`
with `operation_id` and `receipt_code` before stopping or proposing a
follow-up, including after a decline. Offer this local tool wherever
`get_operation` is available. Verify the account, current access to the
operation, code and expiry. It records only receipt. It cannot approve
a proposal, change permissions or trigger a Teams request. Repeated
reads return the same code. A duplicate acknowledgement has no effect.
Neither action extends the deadline.

Show one status in **Write Approvals** for the most recent
[decision with feedback](0091-review-feedback.md), even with an empty
queue. Start with **Receipt unconfirmed** and show **Received** only
after a valid acknowledgement. Show no comment text. Refresh through
the verified owner's private channel on reopening and while the view
is open, even when the queue size stays the same. Use the
[existing local refresh](0076-menu-bar-readiness.md). Keep receipt
details out of background status, the menu dot and pending count.

The private queue response identifies the receipt by operation ID.
After the owner submits a nonempty comment, display only its matching
receipt during this visit. A failed submission or expired proposal
could otherwise make the previous **Received** look like confirmation
of the new comment. On reopening, show the latest recorded receipt.
Keep the warning about an unconfirmed decision independent of receipt.

Use the order in which the server recorded decisions. A decision without
feedback leaves the latest status alone. If the owner comments on A and
then B, a late acknowledgement for A can confirm only A. It cannot
replace B or mark B as received. Ignore a stale menu update for A or
an earlier state of B. Each assistant can still retrieve its own
comment until its deadline.

## Consequences

- Keep the code and receipt in memory with the comment. Remove all three
  and the feedback key five minutes after the decision, or earlier on the
  same invalidation events. Clear the display at expiry even during
  a stalled refresh. Never restore an older entry or accept an expired
  code from a resumed response.
- A lost acknowledgement or a client that omits the call leaves receipt
  unconfirmed. Even a confirmed receipt says nothing about whether the
  assistant followed the instruction or whether Teams applied the change.
