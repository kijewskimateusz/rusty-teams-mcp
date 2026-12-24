---
status: proposed
date: 2026-12-24
superseded-by:
---

# ADR 0071 — Require separate results for code and pull request validation

## Context

The seven suites in [ADR 0067](0067-portable-ci.md) passed for
[#25](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/25),
including the tests of the validation script. The [live check](https://github.com/kijewskimateusz/rusty-teams-mcp/actions/runs/51550792662)
could not start under GitHub's [default policy for public repositories](https://docs.github.com/en/actions/reference/security/securely-using-pull_request_target).
The author could still merge. Correcting a description should give the
author fresh feedback while preserving the test results for the same code.

## Decision

Require a pull request for every change to `main`. Use two required checks
for [issue #27](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/27).
A missing required result blocks a normal merge.

- **Required CI** covers the revision. Keep all seven independent Ubuntu
  suites from [ADR 0067](0067-portable-ci.md) on pull requests and pushes
  to `main`. Require every mandatory job to succeed, including rustfmt
  and Clippy across the Rust workspace and actionlint for workflows.
  Clippy warnings remain visible. Errors, formatting differences and
  missing, cancelled or skipped mandatory jobs block merging.
- **PR validation** checks the description against the changes in the
  pull request. Show all missing items on drafts, including missing
  reviews. A description edit refreshes this result. A title edit may
  trigger the same check, but the title has no effect on its result.
  Neither edit reruns the code tests.

Report `cargo audit` separately. During the initial rollout, findings and
an unavailable audit database are advisory. Distinguish an incomplete
scan from a clean one. A separate issue covers dependency updates and
making the audit mandatory.

Check the structure of the description. Require nonempty `Summary`,
`AI model`, `Tests` and `Review` sections after stripping HTML comments.
Record tests run and omitted. Give each independent review of the
committed diff its own entry. Require at least two entries. Reviewers
verify independence and the disposition of findings. Set the required
GitHub approval count to zero so agent reviews can satisfy the project
rule. Keep the restrictions on planning directories and require an
explanation in the summary for changes under `vendor/`.

Changes to production `macos/*.swift` files require a `Screenshot`
section with a synthetic image or a checked `No visible change` and a
reason. Exclude `macos/Tests/`. Reviewers check for visible changes
elsewhere and verify that screenshots use synthetic data.

The design discussion narrowed the original scope of #27. Authors follow
[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/)
with optional scope for commit subjects and PR titles. Authors and
reviewers handle these conventions, [feature acceptance and issue
references](0073-local-issue-guidance.md) outside CI.

Use `pull_request` with read-only permissions. Keep GitHub's default
restriction on `pull_request_target`. Apply the same rules to every author,
including bots. Remove the `gate: skip` and `gate: no visual` exemptions.
Publish findings and next steps in GitHub Checks and Actions summaries.
Leave comments, labels, draft status and closure to people. Remove
automated reminders, inactivity closure and automatic reruns of failed
validation.

Keep the existing rules against deleting or force-pushing `main` in
their own ruleset with no bypass. Put the pull request and check
requirements in a separate branch ruleset. Use
[strict status checks](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets#require-status-checks-to-pass-before-merging).
Grant repository administrators
[bypass for pull requests only](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository#granting-bypass-permissions-for-your-branch-or-tag-ruleset)
for emergencies such as repairing CI during an outage. Even an emergency
change must go through a pull request.

## Consequences

When two branches pass against the same base and one merges, rebase
the other onto the updated `main` and rerun checks. The extra build
tests the combination of the two changes before the second merge.

Fix existing formatting differences and Clippy errors in a separate
pull request before enforcing those checks. A workflow that fails before
its first job cannot publish its own summary. Use the missing result in
the merge panel and the Actions run history to diagnose startup failures.
Reviewers must check changes to the workflows and validation rules
themselves. The administrator decides whether an emergency warrants a
bypass.

Keep the platform boundary from [ADR 0067](0067-portable-ci.md). Linux
builds remain test-only. A contributor can explicitly report that native
tests did not run. Review known native failures before merging.
[Local publication](0068-local-release.md) still requires verification
on Apple Silicon and remains independent of GitHub Actions.
