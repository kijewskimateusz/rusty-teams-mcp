---
status: proposed
date: 2026-12-24
superseded-by:
---

# ADR 0076 — Show readiness and pending reviews in the macOS menu bar

## Context

An owner who switches apps can miss a request for approval before it
expires ([issue #18](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/18)).
Refreshing only the open panel leaves the icon stale. Showing server
activity alone could also suggest that Teams is ready before the server
has verified a saved sign-in.

## Decision

Use one local status snapshot per [installation](0070-nightly-installation.md)
for the icon, tooltip, VoiceOver and panel. Refresh it while the menu
app runs, including with the panel closed. This replaces the refresh rules
in [0058](0058-menu-bar.md), [0060](0060-menu-server-start.md) and
[0063](0063-menu-message-review.md). The server lifecycle and the owner's
[one-use approval](0048-mcp-reviewed-writes.md) stay unchanged.

The [private owner channel](../../crates/teams-mcp/src/control.rs)
reports readiness and pending reviews independently.

- Fill the speech bubbles when the MCP server is running and the current
  Teams session is verified. A verified session with limited features
  qualifies. A saved verification time or a session running only for
  owner setup is insufficient.
- Show a dot at the top right when any unexpired write awaits review across
  clients. Use the same [queue](../../crates/teams-mcp/src/manager/journal.rs)
  as **Write Approvals**. If the owner needs to verify again, keep the dot
  while the server still reports a pending review. Keep previews and
  decisions behind the existing verification checks.

An exclamation mark suggested an application or sign-in error in menu
bar testing. Use a monochrome dot with a transparent gap around it.
Keep a crescent in the rear bubble on Nightly so the owner can identify
the installation even when macOS does not show a tooltip.

An unreadable snapshot clears the fill and dot. Explain that status
is unavailable and retry locally. Never infer an empty queue from a failed
read. Keep the panel's separate server and Teams session details.

## Consequences

The owner can see that a decision is needed before opening the panel.
The [refresh intervals](../../MCP-PLAN.md#odświeżanie-statusu)
trade a short delay for fewer helper launches while the panel is closed.
Local reads neither start the server nor contact Microsoft. The icon can
reflect a sign-in change only after the server learns of it. Only an
explicit review fetches content, recipients or an approval proof.

[ADR 0092](0092-feedback-receipt.md) uses the local refresh to update
the latest feedback receipt in **Write Approvals**. The menu indicator,
refresh intervals and pending counts stay the same.
