---
status: proposed
date: 2026-12-26
superseded-by:
---

# ADR 0088 — Carry the global review exception over to existing action groups

## Context

The [global switch](../../crates/teams-mcp/README.md#change-or-revoke-approval-rules)
can be enabled before the first grant. Clearing it on upgrade would
interrupt existing workflows. Selecting only actions with a current
grant would also lose a choice the owner explicitly made.

## Decision

Preserve the exact grants and sending scopes on upgrade. Convert an
enabled **Skip individual approvals** switch to the 18 groups in
[ADR 0087](0087-review-exceptions.md#action-groups), including groups
with no current grants. Use this fixed set even if the owner skips
releases. Later groups start with review. New actions in one of the
original groups inherit that group's rule. Omit a separate explanation
of inheritance in the menu and any upgrade notice or confirmation.
Keep the [warnings when granting access](0087-review-exceptions.md#owner-controls).

An off switch, a new profile and a valid older profile that predates
the switch all start with an empty list. Keep the existing
[legacy grant migration](../../crates/teams-mcp/README.md#upgrading-permissions).
An old direct-send setting alone cannot enable exceptions.

## Consequences

If the global switch was on and deletion was blocked, deletion stays
blocked. Its exception is selected but inactive. Before the owner grants
deletion in a chat, the menu warns that every client could then delete
eligible messages there without individual approval. The owner's list
survives a restart, including an explicit choice to clear it.

This interprets the [upgrade criterion in #36](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/36)
at the group level. An upgrade preserves the selected groups and grants.
A later release can add a new action to a selected group. If the existing
grants cover it, clients can perform that action immediately without a
new owner decision or notice.
