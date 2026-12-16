---
status: proposed
date: 2026-12-16
superseded-by:
---

# ADR 0054 — Keep the server source tree self-contained

## Context

[ADR 0049](0049-server-workspace-and-packaging.md) separated the server build
from the desktop application. Keeping the rest of the client in the checkout
left instructions for a GUI that no longer built, duplicate sign-in paths and
patched libraries without a consumer.

## Decision

Use the nine packages named in [Cargo.toml](../../Cargo.toml) as the complete
workspace. Remove the desktop packages, probes, UI assets and packaging scripts.
Remove `vendor/` because its patched UI, audio and WebRTC dependencies served the
desktop application alone. Refer to the [original revision](https://github.com/danieldaeschle/rusty-teams/tree/7210e57d4a73c4ba59b8cefe916f139445c51531)
for the historical implementation.

Keep the private Chromium pipe, Teams sign-in readiness check and Windows
WebView2 sign-in host. Drop the desktop browser selector, call and embed windows,
and calendar account adapters. Preserve database migration history and the
profile format.

## Consequences

The [offline suite](../../scripts/test-teams-mcp.sh) checks a staged copy of
the server and rejects a return of desktop dependencies. The regular build
produces one executable. A future adapter that needs an upstream component
will need to identify the relevant revision and review its dependencies.
