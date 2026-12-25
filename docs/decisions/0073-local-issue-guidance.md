---
status: superseded
date: 2026-12-24
superseded-by: 0077-commit-and-pr-references.md
---

# ADR 0073 — Guide issue linking in the pull request workflow

[ADR 0077](0077-commit-and-pr-references.md) replaces the reference format.
Feature acceptance and issue linking remain outside CI.

## Context

[ADR 0072](0072-pr-issue-references.md) proposed comparing declarations
in a pull request with GitHub's list of issues to close. Both can agree
even when the author mistakenly writes `Refs` for completed work, as in
[#25](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/25).
A change to an issue label can also leave a result on an unchanged pull
request out of date.

## Decision

Keep the [feature acceptance rule](../agents/issue-tracker.md#before-starting)
in the contributor and agent instructions. Before implementing a new
feature, verify that a maintainer applied `status: accepted` to its issue.
The rule follows the work being proposed, regardless of the PR title.

Use the agent instructions and pull request template to help authors
explain the change in `Summary`. Include [issue references](../../GLOSSARY.md#pull-requests)
there when relevant. Without an issue, describe the problem in the same
summary. Drop the separate `Problem` section and its 80-character minimum.
There is no required `Issues` section. Reviewers compare the author's
intent with the scope of the change and the links shown in GitHub.

For completed work, use `Closes #123` in the description of a pull request
to `main`. For partial work or context, use an ordinary reference such as
`Part of #123` or `Refs #123`. Keep issues that should stay open out of
the Development panel's closing links and closing keywords in commits.
Follow [GitHub's linking rules](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue).

Keep issue lookups, label checks and link comparisons out of
[PR validation](0071-pr-checks.md). Changing an issue label or a manual
link requires no CI rerun.

## Consequences

Authors can correct a mistaken link directly. A passing check cannot
establish that the change completes an issue or that a maintainer
accepted a feature. Those judgments remain part of review.
