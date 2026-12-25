---
status: proposed
date: 2026-12-25
---

# ADR 0084 — Test MCP over HTTP separately from the packaged app

## Context

The [DMG check](0069-release-dmg.md) runs tool discovery on a copy of the
app using the offline demo and an empty profile. Removing
[both command paths](0082-http-only.md) leaves a server that requires a
verified Teams session before it can listen. An empty profile cannot
complete that check.

## Decision

Keep the verification requirement in the distributed app. Split the
offline checks for [issue #19](../../ISSUE-19.md#acceptance-criteria)
across three boundaries.

- In Rust, simulate Teams Web and connect independent MCP clients over
  authenticated loopback HTTP. Exercise initialization, tool discovery,
  concurrent use, disconnect and reconnect, grants and owner approvals.
- In the Swift menu tests, check the displayed state, startup preference,
  cancellation, port changes, unexpected exits and HTTP settings reset
  with synthetic data.
- On the app copied from the finished DMG, check the signature, architecture,
  linked libraries, version and bundled helper. Use a disposable profile
  to verify local status, setup, refusal to start HTTP or reveal a token
  before verification, and clean shutdown without opening a browser.

## Consequences

The release checks can run without a Microsoft account or a special
sign-in bypass in the shipped app. Release notes must distinguish the
packaged helper checks from the HTTP tests. The integration suite verifies
the MCP handshake and tool discovery. A separate check with two real
T3 Code threads is optional.
