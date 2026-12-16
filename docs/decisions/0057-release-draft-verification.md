---
status: proposed
date: 2026-12-16
superseded-by:
---

# ADR 0057 — Verify the tested archive before handing over a release draft

## Context

[0055](0055-release-approval.md) proposed preparing releases manually.
[0056](0056-apple-silicon-only.md) reduced each release to one archive and its
checksum. A job can stop after creating a draft or uploading only one file.
Another merge can reach main before the maintainer retries.

## Decision

[Prepare release](../../.github/workflows/build.yml) accepts a confirmed
Cargo version on protected main, pins the event SHA and defaults to a preview.
Only the final job can write releases. It downloads the build artifact by ID,
checks both files against the tested archive digest and generates notes from
the last reachable stable server release or the fork point.

A new draft carries an incomplete title until the remote files pass verification.
A hidden comment binds the tag, source SHA, range base and archive digest.
Retries require that identity, verify existing files, upload only missing files
and preserve the edited description. Publishing stays a manual GitHub action.

## Consequences

The [release guide](../../RELEASE-PLAN.md) replaces the tag-push instructions
in the earlier records. A mismatched draft requires human review. The workflow
cannot prevent someone with repository write access from changing or publishing
a draft outside Actions.
