---
status: superseded
date: 2026-12-18
superseded-by: 0087-review-exceptions.md
---

# ADR 0065 — Select individual conversations in the macOS menu

[ADR 0087](0087-review-exceptions.md#when-access-changes) replaces the
blanket reset on selection changes. A review exception survives while
the profile still permits an action in its group. Picker access remains
private and edits still require the current revision.

## Context

[Menu permissions](0062-menu-permissions.md) show only the scope of a CLI
selection. The owner needs to see and edit that list even when clients have
no directory access.

## Decision

Keep the ordinary permissions summary local and free of identifiers.
Pass selected IDs through a private helper pipe. Only an explicit picker
request reads the signed-in directory through the running server's owner
socket. Reuse its identity checks and directory readers with isolated paging
state. Only the owner sees these results. Matching a link filters loaded rows
locally and never opens a URL.

## Consequences

The menu can show IDs for existing grants outside the loaded pages.
Saving uses the original account-bound revision and replaces only edited
scopes. Changing IDs within Selected resets sending just like changing from
Off to All. MCP clients have no picker tool or access to picker cursors.
