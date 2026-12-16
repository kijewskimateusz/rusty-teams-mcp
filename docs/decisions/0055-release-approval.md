---
status: proposed
date: 2026-12-16
superseded-by:
---

# ADR 0055 — Prepare tested release drafts on demand

## Context

Merges run CI. The [existing workflow](../../.github/workflows/build.yml)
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
