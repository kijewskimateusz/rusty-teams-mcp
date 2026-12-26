---
status: superseded
date: 2026-12-16
superseded-by: 0076-menu-bar-readiness.md
---

# ADR 0058 — Manage a local profile from the macOS menu bar

[ADR 0076](0076-menu-bar-readiness.md) supersedes the restriction on reading
local status with the panel closed. [ADR 0082](0082-http-only.md)
requires the menu app to stay running, even with the panel closed.
[ADR 0083](0083-server-startup.md)
allows automatic verification at launch when the owner has enabled
startup. [ADR 0086](0086-menu-silent-resume.md) extends verification to
launches with startup disabled and to network recovery. Interactive sign-in
still requires an owner action.

## Context

The owner needs to distinguish an active stdio server from a verified Teams
session and stop one profile without deleting its data. A second stdio process
would compete with the AI client for the profile lock.

## Decision

Ship a small, optional AppKit status item and SwiftUI popover in the same
archive as the CLI. Keep the Rust workspace independent of the UI. The app
runs its bundled CLI on demand and uses the existing same-user owner socket.
Local status exposes profile labels, server availability, session phase and
verification time. Only the open popover refreshes local state. Verification
and sign-in are separate, explicit actions that reuse the existing browser
and identity checks.

Quitting requests shutdown of the selected server. It acknowledges after
cleanup and lock release. Keep profile files and stored permissions intact.
The panel cannot review writes, read conversations or start a sync service.

## Consequences

The [stdio lifecycle](0043-standalone-teams-mcp.md) still works with the panel
closed. Clients may reconnect automatically. The CLI remains independently
installable and the bundle carries the same executable for Finder launches.
The menu requires macOS 14 or later and adds Swift compilation to release
packaging. Use synthetic profiles for menu screenshots.
