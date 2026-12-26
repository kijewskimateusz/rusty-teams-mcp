---
status: proposed
date: 2026-12-26
---

# ADR 0090 — Restore the saved port when the owner cancels startup

## Context

After a [port conflict](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/42),
the owner can edit the port before choosing **Retry**. If the owner
chooses **Cancel Start** instead, the open panel can keep that edit
while reopening the panel shows the [saved port](../../GLOSSARY.md#identity-and-access).
The next **Start Server** and **Copy URL** then depend on whether the
owner closed the panel.

Waiting for the startup preference to save would leave the old edit in
place if the save failed. A late reply could also erase a newer edit.

## Decision

Every **Cancel Start** immediately discards the attempted port and any
edit made before the click, including an edit interrupted by a status
outage. Restore the saved port and its URL in **Client Setup**. This
also applies after a timeout or an unexpected server exit.

If no port has been saved, use the [installation default](0070-nightly-installation.md)
of `40615` for numbered releases or `40616` for Nightly. If settings
are unreadable, wait for a successful read before showing a port.
Keep the existing Teams verification requirement for **Client Setup**.

This extends [ADR 0083](0083-server-startup.md). Cancellation still
prevents a late verification from starting HTTP. If saving the startup
preference fails, keep the warning and the option to try saving again.
Keep the restored port even on failure. A later reply must preserve
any edit the owner began after the click.

## Consequences

**Copy URL** continues to use any valid port in the field, even while
the server is stopped. **Retry** still uses the edited port. Only a
successful start saves a port change. Cancellation leaves the saved
port and token intact.
