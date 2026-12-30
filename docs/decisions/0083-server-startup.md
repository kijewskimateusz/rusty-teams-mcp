---
status: proposed
date: 2026-12-25
---

# ADR 0083 — Remember the owner's choice to start the server

[ADR 0086](0086-menu-silent-resume.md) extends silent verification to
launches with server startup off. The saved choice still governs HTTP.
[ADR 0090](0090-cancel-start-port.md) keeps port edits through temporary
interruptions in the open panel. **Cancel Start** restores the saved
port. Confirming a reset or removal also ends the previous attempt,
even if the reply is lost. The rules for saving the port and startup
preference still apply.

## Context

With [HTTP as the only transport](0082-http-only.md), opening a client
no longer launches the server. Requiring a manual start every time the
app opens would add a step to [using Teams from several threads](../../ISSUE-19.md).
Always starting it would undo an explicit stop. An existing port and
token cannot tell us what the owner chose. Copying a token can create
both settings while the server is stopped.

## Decision

Keep a [server startup preference](../../GLOSSARY.md#identity-and-access)
for each [installation](0070-nightly-installation.md). Default to off
on first install and on the first upgrade from a version without this
preference. Preserve the existing profile, grants, journal, port and token.

| Owner action or event | Effect on the next app launch |
|---|---|
| Successful **Start Server** or **Retry** | Start after Teams verification. |
| **Stop Server** or **Cancel Start** | Stay stopped until the owner starts the server again. |
| **Quit**, an unexpected app exit or a server failure | Keep the last saved choice. |
| Confirmed reset of HTTP settings | Stay stopped with the default port and a new token. |
| Confirmed **Remove connection…** | Clear the profile and return to off. |

On launch, allow up to 10 seconds for local status to become available
while a previous helper releases the profile. Retry only the local read.
An owner action takes precedence. After the deadline, a late status or
successful verification can restore controls but starting HTTP requires
an explicit action. Keep the saved choice for the next launch.

When enabled, start once on the saved port with the saved token after
[verifying the same account and home organization](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/22).
If the Mac is offline or Microsoft requires sign-in, the owner can cancel
the pending start. A later successful verification during that launch
starts the server only while that start is still pending. Verification alone
leaves the server stopped when the preference is off.

Keep Teams sign-in and MCP server status separate in the menu. Explain
when the server will start again on the next launch.

| MCP Server | Owner action |
|---|---|
| Stopped | **Start Server** after verification |
| Waiting for Teams | **Cancel Start**, also available before verification |
| Starting… | Wait for the result |
| Running | **Stop Server** |
| Couldn't start | **Retry** or **Cancel Start** |
| Server stopped unexpectedly | **Retry** or **Cancel Start** |
| Initial status timed out with startup enabled | Verify if needed, then **Retry**, or choose **Cancel Start** |
| Stopped but the choice could not be saved | **Cancel Start** to save again or **Start Server** after verification |

Stopping disconnects clients before saving the choice. If that save
fails, keep the option to cancel through a temporary settings outage.
Clear the warning when readable settings confirm startup is off.

If the [port is in use](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/42),
show the failed port even if the panel was closed during startup. The
owner can free it and retry. With Teams verified and the server stopped,
the owner can also edit the port in **Client Setup**. **Retry** uses the
edited port. Reopening the panel during or after a failed attempt restores
the attempted port, regardless of the error. Closing the panel discards
unsubmitted edits. Save a changed port only after a successful start. Keep the
token and remind the owner to update the URL in each client.

On failure, preserve the saved port, token and startup preference.
If the server exits while the menu app stays open, show the failure
until the owner acts. Neither failure triggers a change of port or a
background retry. **Retry** still requires a verified session.

Invalid HTTP settings block startup. If settings become readable again
and startup is enabled, offer **Retry** and **Cancel Start**. Reading
the settings again never starts HTTP. Offer **Reset HTTP Settings…** in
the verified menu while settings are invalid. After owner confirmation, reset only the
[HTTP settings](../../GLOSSARY.md#identity-and-access).
Restore the installation's default port, issue a new token and turn
automatic startup off. Preserve the Teams sign-in, grants and operation
journal. The owner can then start the server and update the clients.

This replaces the explicit verification requirement at launch in
[ADR 0058](0058-menu-bar.md) and the manual start requirement in
[ADR 0061](0061-streamable-http.md). Interactive sign-in remains explicit.
Opening the panel or reading local status never initiates a start.
The owner manages login items in macOS.

## Consequences

The app can remember a request to start even while the server is stopped.
[Readiness](0076-menu-bar-readiness.md) still requires a running server
and a verified Teams session. Quitting closes the server and browser.
A new launch creates fresh MCP sessions as clients reconnect. It never
restores pending approvals or resends interrupted writes.

Store the preference with the port and token in one atomic save. Older
versions reject the new field even when startup is off. Upgrades preserve
existing HTTP settings. [Downgrades](../../RELEASE-PLAN.md#aktualizacja-i-powrót-do-poprzedniej-wersji)
are unsupported.
