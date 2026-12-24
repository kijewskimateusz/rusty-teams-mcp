---
status: superseded
date: 2026-12-24
superseded-by: 0073-local-issue-guidance.md
---

# ADR 0072 — Declare which issues a pull request completes

Superseded by [ADR 0073](0073-local-issue-guidance.md) during design.
The proposed comparison in CI was never deployed.

## Context

[#24](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/24) and
[#25](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/25)
used `Refs` for completed work. Both issues stayed open. Treating every
mention as a request to close would also close unfinished work.

## Decision

Require an `Issues` section in each pull request. Authors can explicitly
declare that there is no associated issue. Otherwise they describe the
[role of each issue](../../GLOSSARY.md#pull-requests).

| Declaration | What the author means | Expected effect of merging into `main` |
|---|---|---|
| `Closes #123` | This completes the issue. | Close the issue. |
| `Part of #123` | This implements part of the issue. | Leave it open. |
| `Refs #123` | This provides context. | Leave its state unchanged. |

[PR validation](0071-pr-checks.md) shows the expected closures and
flags differences between the declarations and the issues GitHub links
for closure. Rely on [GitHub's closing rules](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue)
when the pull request merges.

Keep `Summary`, `AI model` and `Tests` in the description. Require
`Review` with two independent reviews before merging. Include `Problem`
when no issue describes the problem, and `Screenshot` for a visible
macOS interface change. Use synthetic data for screenshots.

## Consequences

Reviewers can distinguish partial work from background references.
They still need to judge whether the change completes the issue.
GitHub can also close issues through commit messages, so a list of linked
issues alone cannot guarantee the final outcome.
