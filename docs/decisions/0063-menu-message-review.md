---
status: superseded
date: 2026-12-17
superseded-by: 0075-wait-for-operation.md
---

# ADR 0063 — Review outgoing messages in the macOS menu

[ADR 0075](0075-wait-for-operation.md) keeps private menu review and
shortens the deadline for message proposals. [ADR 0076](0076-menu-bar-readiness.md)
supersedes the scope and timing of the pending count.
[ADR 0079](0079-choose-a-proposal.md) replaces the oldest-send view with
a queue of all pending changes. The oldest opens on entry. The owner can
choose any row and continue as soon as the server records the decision,
while Teams processes the change. Each decision still needs the selected
proposal's ID and one-use proof. See the
[menu permissions guide](../../crates/teams-mcp/README.md#menu-permissions)
for current sending scopes and review settings.

[ADR 0087](0087-review-exceptions.md) replaces the shared sending mode
and scope-wide reset with separate review choices that survive while
access remains in the group. [ADR 0088](0088-review-exception-migration.md)
preserves the global exception on upgrade. The earlier direct-send mode
alone carries over only the sending scope. Private decisions still apply
to one proposal.

## Context

The [menu permissions](0062-menu-permissions.md) let the owner disable sending
or enable immediate delivery. Requiring review previously needed individual
conversation grants and a terminal for each decision.

## Decision

Store one sending mode per profile. Start with **Off**, allow **Require
approval** and preserve an existing explicit **Send without review** choice.
Both sending modes follow read access. Retain individual CLI grants until the
owner explicitly replaces them. A change to chat or channel access resets
the mode unless the owner selects one for the new scope.

Use the [existing owner queue and dispatch checks](0048-mcp-reviewed-writes.md).
Status exposes a count in the local menu only. On request, the panel reads
the oldest pending send from the running server. Show the recipient and
outgoing content with **Decline** and **Approve**. Use the verified chat
type and topic for replies too, since a group may have just two members.
Use the available space to decide when to offer **Show more**. Keep the
buttons and first-frame thumbnails visible when scrolling a long message.
The terminal still shows account, thread, recipient and attachment details.
Both preview and decision restrict the menu to sending. All other operations
keep their individual rules.

Pass the operation ID and one-use proof through private pipes and the
same-user owner socket. A decision cannot act on a different queue item.
Keep content and proofs out of the ledger, command line, status and MCP
results. The owner still needs to isolate any agent with shell access to
the same OS account if independent approval is required.

## Consequences

The panel refreshes the count on opening, explicit refresh and decisions.
A proposal expires after ten minutes. Closing the preview leaves the proposal
pending. Approving or rejecting consumes it for both the menu and terminal.
The owner explicitly opens the next proposal after seeing the result.
A delivery with an unknown outcome requires checking Teams before retrying.
