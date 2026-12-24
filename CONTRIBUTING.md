# Contributing to teams-mcp

Most of this code is written with AI agents, and that is welcome here. Just say which model did the work.

## Before you start

| Step | What |
|---|---|
| 1 | Read [GUARDRAILS.md](GUARDRAILS.md): where the app must match Teams and where it may differ. It wins over any habit. |
| 2 | Check [ROADMAP.md](ROADMAP.md), mainly "Out of scope". Features listed there are not merged. |
| 3 | Search open pull requests and issues for the same topic. For a feature, open an issue first and wait for the `status: accepted` label. |
| 4 | Read the notes under [docs/decisions/](docs/decisions/README.md) for the area you touch. |

## AI use

| Rule | Detail |
|---|---|
| Name the model | Every pull request names the tool and model that wrote the change. It tells the reviewer how closely to look. "None" is a valid answer. |
| Review before the PR | At least two independent reviews of the local diff, each by a reviewer that did not write the change (a fresh agent session or subagent, or a review command). Fix or answer every valid finding and list them in the PR. Details in [AGENTS.md](AGENTS.md#before-the-pr-leaves-draft). |
| Report only what ran | Say what you tested and what you could not run. No "works" without a run. For native results include the app version, macOS version and tested SHA. A bug report names the version and OS where it happens. |
| Keep it short | A summary of a few sentences. Long generated descriptions get sent back. |
| No real data | Nothing from a real Teams account in code, tests, logs or screenshots: no names, chats, ids or tokens. Use `--demo`. |

## Pull requests

- One topic per pull request. No unrelated refactors, no formatting of files you did not change.
- End each commit with `Refs: #123` using the actual GitHub issue number. Keep closing keywords in the PR description.
- Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) for commits and PR titles. Use `type: message` or `type(scope): message`. Choose `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `chore`, `ci` or `build`. Use lowercase for an optional scope. Omit emoji.
- GitHub uses PR titles in generated release notes. Write from the user's perspective, for example `fix(chat): keep replies in the selected thread`. See the [release guide](RELEASE-PLAN.md).
- Keep at most five PRs open, including drafts. Rebase on `main` when it changes. Address review feedback or explain why you left the code as is.

## When a PR is ready for review

Fill in the [PR template](.github/pull_request_template.md). The read-only
[PR validation](.github/workflows/pr-gate.yml) check lists missing information
on every PR, including drafts and bot contributions. It ignores HTML comments
and fenced examples. Edit the description to refresh the check. Title edits
may also refresh it. Neither edit reruns the [code checks](#portable-checks).
People manage comments, labels, draft status and closure.

| Section | What to include |
|---|---|
| `## Summary` | Describe the problem and change. Include each issue from the commits once. Use `Closes #123` for issues the PR completes on `main` and `Refs: #123` for the rest. Explain any change to `vendor/`. |
| `## AI model` | Name the tool and model, or write `None`. |
| `## Tests` | Report what ran and what you skipped. Include native results with the tested SHA, app and macOS versions, or say you did not run native tests. |
| `## Review` | Use two or more separate top-level bullets, one per independent review of the same committed diff. Identify each reviewer. Nest findings and their resolution under each review. |
| `## Screenshot` | For production `macos/*.swift` files, embed a screenshot with synthetic data or write `- [x] No visible change` and explain why on the same line. Changes confined to `macos/Tests/` do not require this section. |

Keep `openspec/`, `.specify/` and `.kiro/` out of the diff. Before leaving
draft, run `python3 .github/scripts/pr_gate.py --dry-run <PR number>`.
It uses the same description and path checks as CI. Resolve any errors.

Reviewers check titles, issue acceptance, intended closures, review independence
and the actual evidence, including visible changes outside Swift. Follow the
[review checklist](docs/agents/issue-tracker.md#review). CI does not read
issue labels or enforce links, commit messages or PR titles.

### Missing checks

Check for a merge conflict and pending approval to run a fork's workflow.
Open Actions for the latest revision. Look for **Server tests** and
**Pull request description**, including runs that failed to start. A startup
failure can leave a required check pending without a job log. Inspect the
workflow error, permissions and event type before retrying. If validation
cannot read the full diff, check API access and the 3,000-file limit.
A pending required result prevents a normal merge once the
[branch rules](PR-PLAN.md#ochrona-gałęzi) are enabled.

## Build and test

Follow the [server build instructions](README.md#build-and-test-from-source) on a Mac with Apple Silicon. Run `cargo test --locked -p <package> <module>` for the modules you change. For workspace and packaging changes run `task test`. It uses cached dependencies. Keep account tests separate, with explicit grants and a disposable profile.

The active workspace is listed in [Cargo.toml](Cargo.toml). The server demo runs with `cargo run --locked -p teams-mcp -- stdio --demo`. The client communicates over standard streams, so keep stdout free of unrelated output.

### Portable checks

[`Required CI`](.github/workflows/test.yml) requires success from all
[nine Ubuntu jobs](CI-PLAN.md#co-potwierdza-required-ci) for the same revision.
Clippy errors fail the check. Warnings remain visible. Record any known native
failure before merging. Use `task build REF=<commit>` on a
Mac with Apple Silicon to verify Swift, macOS integration and the DMG.

To reproduce the Ubuntu jobs, use stable Rust with rustfmt and Clippy, a C compiler,
Git, Python 3.11.4+, Node.js 22 and actionlint 1.7.12. The release automation suite also needs
[Task](https://taskfile.dev/docs/installation) 3.48+. It runs the actual
[Taskfile](Taskfile.yml) with a local GitHub CLI double. Start with a fresh staging directory.

```bash
python3 -B scripts/package-teams-mcp.py --stage standalone
(cd standalone && cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')")
scripts/test-portable.sh rust standalone
scripts/test-portable.sh security standalone
scripts/test-portable.sh integration standalone
scripts/test-portable.sh formatting standalone
scripts/test-portable.sh clippy standalone
actionlint -shellcheck="" -pyflakes=""
python3 -B -m unittest discover -s scripts
node --test crates/chatsvc/tests/trouter_observer.mjs crates/session/tests/file_transfer.mjs
python3 -B -m unittest discover -s .github/scripts
```

The script sets `TEAMS_MCP_LINUX_TESTS=1` for its own Linux debug builds.
The integration job also checks that a normal build stays blocked after
the test build. Linux is unsupported for deployment.

`Dependency audit` reports RustSec findings separately. An incomplete scan
or a finding does not affect `Required CI`. Reproduce privately with
`cargo audit --no-yanked --file Cargo.lock` using cargo-audit 0.23.0.
The scan excludes checks for withdrawn crates. Follow [SECURITY.md](SECURITY.md)
for individual reports.

## Code

- Small modules, full variable names (`request_id`, not `rid`).
- Comments only where the code cannot show the reason: ordering, timing, a workaround for outside behaviour.
- Every non-Graph endpoint sits behind its own named module.

## Testing with a real account

Use your own account or a test tenant and follow the table in [GUARDRAILS.md](GUARDRAILS.md#testing-with-a-real-account). Clean up afterwards.
