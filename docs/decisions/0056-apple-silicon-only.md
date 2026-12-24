---
status: superseded
date: 2026-12-16
superseded-by: 0067-portable-ci.md
---

# ADR 0056 — Support only macOS on Apple Silicon

Superseded by [ADR 0067](0067-portable-ci.md), which retains the supported
platform and changes where tests run.

## Context

The fork's [sign-in and resume checks](../../MCP-PLAN.md#próby-rozstrzygające-o-wykonalności-w-etapie-2)
used Chrome on macOS. Supporting more systems would require maintaining
additional browser discovery, profile protection and packaging paths and testing
sign-in on each platform.

## Decision

Build, test and distribute the server only for `aarch64-apple-darwin` on a
native Rust host. The [workspace](../../Cargo.toml) contains eight crates.
Use the [installed browser](../../crates/browser/src/discovery.rs), a private
Chromium DevTools pipe and a same-user Unix socket for owner commands.

Run [server tests](../../.github/workflows/test.yml) and [packaging](https://github.com/kijewskimateusz/rusty-teams-mcp/blob/3c5b29b9b8eb596cf70868edb748d9b215eb11ef/.github/workflows/build.yml)
on `macos-15`. The [packager](../../scripts/package-teams-mcp.py) requires an
arm64-only Mach-O executable. Ship one `.tar.gz` archive and its `.sha256` file.

## Consequences

This replaces the platform choices in [0045](0045-isolated-browser-control.md),
[0049](0049-server-workspace-and-packaging.md) and [0054](0054-server-source-boundary.md),
and the asset count in [0055](0055-release-approval.md). Profile isolation and
owner approval still apply. The [manual release process](../../RELEASE-PLAN.md)
remains a proposal. A `v*` tag push still triggers publication.
