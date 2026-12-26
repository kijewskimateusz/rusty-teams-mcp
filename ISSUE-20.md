# Choose and understand the Teams change waiting for my approval

Scope for [#20](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/20).
File sharing and partial file outcomes belong to
[#37](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/37).

## User need

I have a reply to review in the Planning chat and a reaction waiting
in a channel. I need to see where the reply will go, which message it
quotes and exactly what my assistant wrote. Once the server accepts my
decision, I want to review the reaction while my assistant checks the
reply's outcome.

## What success looks like

- [ ] With one pending change, opening **Write Approvals** takes me
  straight to its preview. With several, I can see them in arrival order,
  oldest first, with the first preview expanded. Each summary identifies
  the action, target, one line of context where available and the local
  review deadline.
- [ ] I can decide on any request in any order. Opening another row
  collapses the previous preview and expands the selected one in place.
  The rows keep their positions as I switch previews.
- [ ] I can understand the action, its target and its effect without
  reading technical fields. I can expand the details if needed.
  The confirmation button names the action.
- [ ] I can review a reply while another request arrives or expires.
  My decision applies only to the proposal I opened. Closing a preview
  leaves it pending. An unavailable proposal cannot authorize a different one.
- [ ] Once the server acknowledges my approval or decline, only that row
  disappears. The remaining rows stay collapsed until I choose one,
  even if only one remains. I can open any of them immediately while
  Teams processes an approved change. Reopening **Write Approvals**
  expands the oldest pending request again.
  A double-click cannot decide a second request.
  If the server cannot confirm my decision, the menu tells me so.
- [ ] When I decline the reaction, my reply is unaffected. When I approve
  the reply, it can be sent at most once to the intended conversation
  and thread, subject to the existing account and permission checks.
- [ ] A change in the membership of the selected group chat or channel
  alone does not block a send. An edit to the original message alone
  does not block a reply.
  The reply text stays as approved. Where Teams includes a quote, the
  server generates it from the original as read when preparing the send.
- [ ] For any change awaiting my decision, the assistant can tell me
  once what needs approval, where to review it and when it expires.
  It can follow the same operation without resubmitting the change.

## Scope

Use the existing macOS menu, indicator and operation status checks.
Keep system notifications and a history of completed operations out of
this change. [#39](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/39)
covers [feedback to the assistant](ISSUE-39.md) on approvals and
declines, including requests for follow-up actions.
[#36](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/36)
covers automatic execution by action. [#28](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/28)
covers requiring review for an individual message.
[#38](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/38)
covers a common five-minute review window. Show the deadline supplied by
the server even when a newer request expires sooner.

Keep previews of embedded images. The upload pause and the handling
of forwards containing a document, including mixed batches, belong to
[#37](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/37).

See the proposed [review flow](docs/decisions/0079-choose-a-proposal.md),
[assistant guidance](docs/decisions/0080-pending-review-guidance.md) and
[scope of message approval](docs/decisions/0081-message-approval-scope.md).

### What the owner approves

For an ordinary chat message, channel post or reply, approval covers
the chosen conversation, any addressed message and the content supplied
by the assistant. Teams determines who can see the conversation.
The assistant judges whether a reply still makes sense after an edit.
The preview shows the original as context. The generated quote may
reflect a later edit. Subsequent edits do not trigger another send.

Keep the [existing safeguards](docs/decisions/0048-mcp-reviewed-writes.md)
for the account, permissions, explicit mentions and missing or ambiguous
reply targets. Preserve version checks for edits, deletions and restorations.

## Verification

Use synthetic requests from two clients, the private owner channel and
an isolated profile. Submit A, B and C in that order. Open B and verify
that A collapses and B stays between A and C. Approve B and delay the
Teams response. Verify that A and C remain collapsed in order and that
I can open C while A is pending. Decline C. A stays collapsed until
I select it or reopen **Write Approvals**. Repeat with a decline for B
and verify zero sends for B.
Check the selected operation IDs and the simulated Teams write counts.

Include two similar proposals, a double-click and a stale selection.
Drop the response to a decision and check that a change in the queue
count alone cannot confirm it. Change the group membership and edit the
original before dispatch in separate tests. Inspect the generated quote,
unchanged reply and destination. Simulate another edit after generation
and verify there is still only one send. Check that a missing target or
a revoked permission prevents the send.
Check the pending instructions and subsequent status over both stdio and
Streamable HTTP. Verify that losing owner verification hides private data.
