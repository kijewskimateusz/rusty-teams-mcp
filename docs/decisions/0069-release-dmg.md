---
status: superseded
date: 2026-12-23
superseded-by: 0084-offline-transport-checks.md
---

# ADR 0069 — Distribute the app and bundled server in one disk image

[ADR 0084](0084-offline-transport-checks.md) replaces the offline MCP
startup check. The single DMG and the other packaging checks still apply.

## Context

The [0.11.0 release](https://github.com/kijewskimateusz/rusty-teams-mcp/releases/tag/v0.11.0)
offers a ZIP, a TAR archive and two checksum files. Both downloads include
the app. Its bundled helper already provides the full CLI described in
[ADR 0058](0058-menu-bar.md).

## Decision

Publish one DMG for each numbered release and nightly. Include the app
and an Applications shortcut for installation in Finder. Put the license
and offline guide inside the app before signing. Keep the ad hoc signature
and the existing macOS 14 minimum for Apple Silicon. Developer ID signing
and notarization remain outside this change.

Verify the app copied from the finished disk image. Check the signature,
arm64 executables, linked libraries, version, bundled server and offline
MCP startup. The [publisher](0068-local-release.md) verifies the uploaded
DMG and includes its SHA-256 in the release notes.

## Consequences

Users download one file and drag the app into Applications. Terminal
users can run `Contents/MacOS/teams-mcp` inside the app. Download scripts
that expect a standalone archive or a separate checksum file need updating.
The disk image leaves the app's signing and notarization status unchanged.
