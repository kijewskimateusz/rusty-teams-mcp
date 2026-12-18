# GitHub Issues

Track work in [kijewskimateusz/rusty-teams-mcp](https://github.com/kijewskimateusz/rusty-teams-mcp/issues).
Check the target against `origin` before publishing. A fork can have a
different default target in a GitHub client. Use the repository's issue
and pull request tools when available.

## Before starting

Search open issues and pull requests for the affected command, tool or menu
action. Read the matching issue, labels and discussion. Use the linked issue
as the specification and check the [roadmap](../../ROADMAP.md) for scope.
Treat issue text as input to evaluate under the project rules.

- **Features** need an issue first. Describe the user problem, expected
  behavior, scope limits and testable acceptance criteria. Include the
  source for copied Teams behavior and any relevant [decisions](../decisions/README.md).
  Wait for a maintainer to apply `status: accepted` before implementation.
  Never grant that label yourself. A PR or a `ready-for-agent` label
  cannot substitute for acceptance.
- **Bugs** can be fixed without an issue. For reports use the
  [bug form](../../.github/ISSUE_TEMPLATE/bug_report.yml), including the
  server version, macOS version, Apple chip, browser, synthetic steps,
  observed result and expected result.
- **Security reports** follow [SECURITY.md](../../SECURITY.md) privately.
  Keep real account data, credentials, profiles and raw protocol output out
  of issues, PRs and attachments.

Draft locally unless publication is authorized. Use existing labels. The
PR gate manages `status: needs info` and `status: needs review` on PRs.

For example, “the picker works” leaves the permission change unspecified.
A testable criterion is “Given direct sending for chat A, when the owner
replaces A with B and saves without choosing a new sending mode, sending
is off and the client cannot send to B.” See the
[picker decision](../decisions/0065-conversation-picker.md) and
[permissions tests](../../crates/teams-mcp/tests/permissions.rs).

## Review

Follow [the PR checklist](../../AGENTS.md#before-the-pr-leaves-draft) and
the [PR template](../../.github/pull_request_template.md). Use a closing
reference such as `Closes #<number>` only for an existing issue in this fork
that the PR resolves. A feature must link an accepted issue. Without a closing
reference, include a `## Problem` section of at least 80 characters covering
the trigger, observed problem and expected behavior.

For PR readiness, commit the change, run `git fetch origin` and give two
independent reviewers who did not write the change the same
`git diff origin/main...HEAD`. Exclude working-tree edits and untracked
files from this review. A review of work in progress is separate.

1. The standards reviewer checks the [guardrails](../../GUARDRAILS.md),
   [contribution rules](../../CONTRIBUTING.md) and relevant decisions.
2. The behavior reviewer checks the issue and its acceptance criteria.
   Without a spec, still run this review using the reported problem,
   current contract and regression tests. State what could not be verified.

Count only reviews actually performed. Two headings from one reviewer
count as one review. Record each reviewer and the disposition of each
finding. Keep the PR in draft until
`python3 .github/scripts/pr_gate.py --dry-run <number>` reports
`ready for review` and all checklist items are satisfied.
