---
status: superseded
date: 2026-12-24
superseded-by: 0078-commit-issue-references.md
---

# ADR 0077 — Carry issue references from commits into pull requests

Superseded by [ADR 0078](0078-commit-issue-references.md) during design.

## Context

[GitHub](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue)
can show a commit in an issue's history without linking its pull request.
[ADR 0073](0073-local-issue-guidance.md) used different labels for partial
work and context even though both leave the issue open.

## Decision

End each commit with `Refs: #123`. When creating or updating the PR, list
each referenced issue once in the visible summary. Keep `Refs: #123` unless
the PR completes that issue and targets `main`. Then use `Closes #123`.

## Consequences

The author or agent copies the numbers into the description. GitHub adds
a [backlink](https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/autolinked-references-and-urls#avoiding-backlinks-to-linked-references)
to the PR in the issue history. The closing form also links the PR in
Development and closes the issue on merge. CI stays read-only.
