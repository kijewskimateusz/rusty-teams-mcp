---
status: proposed
date: 2026-12-26
---

# ADR 0090 — Keep port edits in the open panel and restore the saved port on cancellation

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

Only the owner can make an [unsubmitted port edit](../../GLOSSARY.md#identity-and-access).
Restoring a value or clearing the field in response to a status change
never creates an edit. The owner can also type the installation default
or clear the field, so the text alone cannot tell us who changed it.

While the server is stopped, keep the edit in the open panel if the
menu temporarily loses local status, cannot read HTTP settings or needs
to verify Teams again. This applies even before the first start attempt.
Once settings are readable and Teams is verified again, restore the edit.
When restoring an edit, reopen **Client Setup** if the interruption
hid the expanded section. The owner can then see which port the next
start will use or why the button is disabled. Keep the token masked.
If the owner collapsed the section, leave it collapsed. Closing the
panel discards the edit.

When the owner confirms **Reset HTTP Settings…** or **Remove connection…**,
end the previous start attempt and discard both the attempted port and
the edit immediately. Cancelling either prompt keeps both. The helper
can finish the operation before its reply is lost. Waiting for the reply
could bring an old port back after a reset or into a new profile.

If the menu cannot confirm the operation, tell the owner and use the
next readable settings for the port and startup preference. Keep
**Cancel Start** available if startup is still enabled and the server
is stopped. As in [ADR 0083](0083-server-startup.md), reading settings
never starts HTTP.

## Consequences

**Copy URL** continues to use any valid port in the field, even while
the server is stopped. **Retry** still uses the edited port. Only a
successful start saves a port change. Cancellation leaves the saved
port and token intact. If a reset or removal fails, the owner may have
to enter the port again.
