---
status: superseded
date: 2026-12-16
superseded-by: 0082-http-only.md
---

# ADR 0049 — Build and distribute the standalone server

[ADR 0082](0082-http-only.md) retires the stdio transport and offline
demo. The [workspace boundary](0054-server-source-boundary.md) and
[DMG verification](0069-release-dmg.md) still apply.

## Context

Selecting a default Cargo package left desktop libraries in dependency resolution,
kept the HTTP router in the demo and let release jobs publish the desktop client.
An interactive Teams Web sign-in still needs the browser adapter on Unix and the
WebView2 host on Windows.

## Decision

Use an explicit [workspace](../../Cargo.toml) with nine members and one executable.
Keep the upstream application sources and patched dependencies outside the workspace.
The MCP library contains the bounded stdio transport, read grants and a synthetic
read-only router. Live tools and the owner connection belong to the server.

[CI](../../.github/workflows/test.yml) stages just the manifests, lockfile,
license, member sources, assets and tests. The build jobs package a native
executable with the license and an offline guide. Before producing a checksum
the [packager](../../scripts/package-teams-mcp.py) unpacks the archive, checks
macOS linkage and runs tool discovery in two local profiles.

## Consequences

The application and its old install scripts are outside this release process.
The user chooses where to put the executable and explicitly configures a client.
Server tests can run without a graphical session or account. Real browser and
organization behavior still require separate interactive checks. Adding a local
package requires updating workspace membership and the isolated build check.
