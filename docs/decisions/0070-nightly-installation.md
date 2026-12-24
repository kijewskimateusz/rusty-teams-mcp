---
status: proposed
date: 2026-12-24
superseded-by:
---

# ADR 0070 — Install nightly builds separately from numbered releases

## Context

Renaming the app alone would leave both builds using the same profile.
An experimental build could inherit the owner's direct sending grants,
attach to the other server or stop it from the menu.

## Decision

Treat the [nightly](../../GLOSSARY.md#release-verification) and numbered
apps as separate installations. Keep [one Teams session](0059-single-session.md)
per installation. Give the nightly app its own bundle identifier.

| Default | Numbered release | Nightly |
|---|---|---|
| App | `Teams MCP.app` | `Teams MCP Nightly.app` |
| Data directory in Application Support | `RustyTeamsMcp` | `RustyTeamsMcpNightly` |
| [Loopback HTTP port](0061-streamable-http.md) | `40615` | `40616` |

Each menu and its bundled CLI use the same installation's profile.
Keep sign-in, permissions, approvals, operation journal, server lock,
owner socket and HTTP credentials separate. The first nightly starts
signed out with no grants. Later nightlies update that installation.

## Consequences

The two apps can run side by side. The owner signs in and grants access
independently in each. Stopping a server, rotating its token or logging
out in one installation leaves the other running with its settings intact.
