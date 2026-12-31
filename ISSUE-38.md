# Give me five minutes to review any Teams change

Local plan for [#38](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/38).
[ADR 0094](docs/decisions/0094-write-deadlines.md) sets separate deadlines
for review, dispatch and confirmation. It revises the timing rules in
[#17](ISSUE-17.md). Keep the [review queue](ISSUE-20.md) and its current
display. Moving the deadline into **Details** belongs to
[#46](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/46).

## What the owner sees

If a reaction and a reply arrive together at 12:00:00, I can decide on
either one before 12:05:00. If I approve the reaction at 12:04:59, it
leaves **Write Approvals** immediately. The server still has 30 seconds
to start it, even if another change occupies the Teams session.

| What happens next | What the assistant can tell me |
|---|---|
| The reaction starts at 12:05:03 and the server verifies success at 12:05:08 | “Teams added your reaction.” |
| The reaction is still queued at 12:05:29 | “You approved the reaction, but it expired before the server could send it.” |
| Execution starts at 12:05:03 and the outcome is still unverified at 12:06:03 | “I couldn’t confirm the reaction. I can check the same operation later.” |
| I leave the reply pending until 12:05:00 | “The approval deadline passed. No reply was sent.” |

## Rules for every write

1. **Review.** Count five minutes from operation creation. The menu list,
   preview and MCP's `review_before` refer to the same instant. Only the
   verified owner can decide through the private channel. Record the
   decision strictly before the deadline. Show approval instructions
   only while the operation is in `pending_review`.
2. **Dispatch.** A recorded approval gives the operation 30 seconds to
   enter `executing`. An automatic write has 30 seconds from creation.
   Include time waiting for the Teams session and rechecking the account,
   organization, permissions, target and applicable versions. At the
   cutoff, expire work still in `queued`. A write that started in time
   can finish all authorized steps under the existing service timeouts.
3. **Confirmation.** Give the assistant up to 60 seconds from the first
   transition to `executing`. For rejection or expiry before execution,
   count from the rejection or expiry itself, even if verification starts
   later. Return a verified result immediately. All clients share the
   deadlines, including clients that join late.

### Changes to automatic approval

If the owner turns off a [review exception](ISSUE-36.md), return only
that group's unexpired automatic writes still in `queued` to review. A write
created at 12:00:00 and moved to review at 12:00:20 has until 12:05:00
for a decision. Its former 12:00:30 dispatch deadline no longer applies.
Approval at 12:01:00 gives it until 12:01:30 to start.

Turning the exception back on leaves pending proposals alone. Preserve
individual approvals. Never reopen an operation that has started, even
when the client has lost the response. Revoking a required grant still
expires dependent unsent work. Reinstating access cannot revive it.

### Scheduled messages and expiry

Limit both review and dispatch to the earliest applicable delivery time.
Creating a draft uses the proposed time, cancellation uses the existing
time and an update respects both. A change to a draft due at 12:03:00
approved at 12:02:55 has less than five seconds to start, even if the new
delivery time is 12:30:00. Preserve the final Teams scheduling checks.

If a valid request becomes overdue during preparation, return `expired`
with its operation ID and retain its idempotency key. Show no proposal and
make no Teams write. Keep validation errors for initially invalid inputs.
For updates and cancellations, a missing draft or a version mismatch at
the first read leaves the original request unverified. Keep `not_found`
or `version_conflict` in that case.

For a verified `expired` result, distinguish a missed owner decision,
a missed start and a scheduled delivery cutoff. In the last case the
assistant can say “The draft was already due, so I couldn’t reschedule
it.” This gives no evidence that Teams delivered the original draft.
Preserve unrelated errors and the original cause on later checks.
A timeout checking status cannot establish expiry.

## Following the outcome

The initial automatic write call shares the confirmation deadline with
timed status checks. If it reaches the cutoff, return the operation ID
and report that the outcome is unconfirmed. Keep all existing identity
and access checks. Never expose an unverified outcome or approval proof.

| Result | Assistant action |
|---|---|
| `pending_review`, `queued` or `executing` | Follow the same ID with `get_operation`. Each timed call accepts 1–30 whole seconds. Prompt once when the owner needs to act. |
| `request_timeout` with `wait_timeout` | Check the same ID again while time remains. |
| `request_timeout` with `confirmation_timeout` | Stop automatic checks. Further timed checks return the same timeout. A later authorized lookup without `wait_seconds` can retrieve the verified outcome. |
| `unknown` | Report uncertainty if the existing delivery checks cannot confirm the write. Never resend automatically. |
| `rejected`, `expired` or `failed` | Explain the outcome and stop dependent work. |
| `succeeded` | Continue dependent work. Refresh first if it needs a new version and `cache_pending` is true. |

Keep the seven-day deduplication period. During that period an identical
retry refers to the original operation. Reusing the key with different
arguments still conflicts. A timeout, cancellation of a wait, restart
or retry never authorizes another write or renews a deadline.
Keep existing recovery rules for interrupted writes and unsent proposals.

## Synthetic acceptance tests

Use an isolated profile, a controlled clock, two HTTP clients and the
private owner channel. Count simulated Teams writes per operation.

- [x] Submit a message and reaction together. Compare list, preview,
  retry and status deadlines across both clients. Reject a decision at
  exactly five minutes. Verify zero writes for expired proposals.
- [x] Hold another write in progress and approve at 12:04:59. In one run
  let dispatch start at 12:05:03. In another, keep it blocked until
  12:05:29. Expect one write in the first case and zero in the second.
  Repeat with a slow target check.
- [x] Let an automatic write expire after 30 seconds. Separately switch
  review back on while queued, approve and check that the old timer and
  worker cannot expire or duplicate the new approval. Repeat the switch
  during execution and after delivery. No new proposal may appear.
- [x] Create, reschedule in both directions and cancel a draft. Let a
  cutoff pass during preparation and during queueing. Verify the three
  time-related expiry causes across these and the review and dispatch tests.
- [x] Stall verification for a rejected reaction and an expired reaction
  separately. Check just before and at 60 seconds, then retry with and
  without `wait_seconds`. Recover the original outcome with zero writes.
- [x] Delay an automatic write beyond 60 seconds. Check the original ID
  from both clients, then verify late success with exactly one write.
  Drop a response separately and verify that an uncertain outcome stays
  uncertain without matching evidence.
- [x] Let a multi-step operation cross its dispatch deadline between
  steps. Verify each authorized step runs once. Repeat with revoked access
  and preserve the existing safeguards.
