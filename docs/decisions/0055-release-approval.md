---
status: superseded
date: 2026-12-16
superseded-by: 0068-local-release.md
---

# ADR 0055 — Prepare tested release drafts on demand

Superseded by [ADR 0068](0068-local-release.md). The maintainer initiates
publication locally and the draft holds the upload during verification.

## Context

Merges run CI. The [existing workflow](https://github.com/kijewskimateusz/rusty-teams-mcp/blob/3c5b29b9b8eb596cf70868edb748d9b215eb11ef/.github/workflows/build.yml)
publishes immediately on a tag matching `v*`. A maintainer needs to group
merged changes and review the release notes and packages before publication.

## Decision

The [proposed release process](../../RELEASE-PLAN.md) starts manually on a
specific revision of `main`. Validate the requested version against the
workspace, binaries and archive names. Prepare a GitHub Release draft with
generated notes and the three tested native archives and checksums. The
maintainer chooses when to publish the reviewed draft.

## Consequences

A newer merge cannot change the selected revision. Preparation can fail or
be retried without publishing a partial release. Replacing the current tag
trigger and configuring publication permissions remain separate implementation
work. This proposal leaves the current Actions workflows unchanged.
