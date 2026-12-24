---
status: proposed
date: 2026-12-24
superseded-by:
---

# ADR 0078 — Reference GitHub issues in commit messages

## Context

[ADR 0077](0077-commit-and-pr-references.md) required authors to repeat
issue numbers in the pull request description.

## Decision

If a commit relates to a GitHub issue, end its message with `Resolves #123`
using the actual issue number. The PR description needs no issue reference.

## Consequences

By default, [GitHub closes the issue](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue)
when the commit reaches `main`, even if more work remains. The commit alone
does not link the PR in Development.
