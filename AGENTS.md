# AGENTS.md

teams-mcp is a local Rust MCP server for Microsoft Teams. It uses stdio or local Streamable HTTP and one isolated Teams Web session.

## Read first

- `GUARDRAILS.md`: where the app must match Teams and where it may differ. It wins over everything else.
- `CONTRIBUTING.md` before you start: scope, when to open an issue first, PR rules.

## Agent skills

To restore the local skills from `skills-lock.json` in a fresh checkout, run `npx --yes skills@1.12.2 install --frozen-lockfile -a codex`.

These project rules override the defaults in `.agents/skills/`. Pass the relevant rules to every reviewer and subagent. When a skill calls another skill and your agent has no Skill tool, read and follow `.agents/skills/<name>/SKILL.md`.

- Use the shared [glossary](GLOSSARY.md) and [domain guide](docs/agents/domain.md). For `grill-with-docs`, `domain-modeling` and architecture work, record decisions only in `docs/decisions/`. Mark replaced records as superseded and link to their successors. Never delete them or create `docs/adr/`.
- Use [GitHub Issues for this fork](docs/agents/issue-tracker.md). The tracker is already configured. Only a maintainer can accept a feature.
- For `diagnosing-bugs` and `tdd`, use synthetic fixtures. Never request, capture or replay a real account's traffic, HAR, logs or screenshots, even with secrets redacted. The stdio demo is read-only. Test writes with `cargo test --locked -p teams-mcp --lib browser_session::changes::`.
- For `code-review` before a PR leaves draft, use the [review rules below](#before-the-pr-leaves-draft) and the [tracker guide](docs/agents/issue-tracker.md#review). Both reviewers must examine the committed diff even when there is no spec.

## Commands

| Task | Command |
|---|---|
| Run with demo data | `cargo run --locked -p teams-mcp -- stdio --demo` |
| Format | `cargo fmt -p <package>`, never `cargo fmt --all` |
| Test a changed module | `cargo test --locked -p <package> <module>`. Use the name from the crate manifest. The package for `crates/core` is `teams-core`. |
| Native workspace checks | `task test` with Task 3.48+ and cached dependencies. Add `TAG=nightly` for the separate installation |
| Portable Rust checks on Ubuntu | `scripts/test-portable.sh <rust\|security\|integration\|formatting>` after [staging and fetching dependencies](CONTRIBUTING.md#portable-checks) |
| Test release automation offline | `python3 -B -m unittest discover -s scripts` with Task 3.48+ |
| Validate a native package | `task build REF=<commit>` for a commit. For local edits, run `task package` |

The only supported platform is macOS on Apple Silicon. Use native Rust (`aarch64-apple-darwin`). GitHub Actions runs seven portable suites on Ubuntu. The Linux server executable is for tests only. `Required CI` covers portable checks. Record native verification separately for the tested commit.

## Rules

- No data from a real Teams account in code, tests, logs or screenshots. Use `--demo`.
- Testing on a real account follows the table in `GUARDRAILS.md`: nothing to other people without the account owner's yes, clean up afterwards.
- Teams behaviour you copy needs a source. `docs/research/` is local and may be missing. Name the source in the PR (Teams docs, a screenshot, the web client). If you have none, ask in the issue.
- Test owner controls through the macOS menu and private Rust helper with an isolated synthetic profile. Keep permission edits and write decisions out of MCP.
- Keep stdout for MCP frames. Preserve the owner approval, conversation scope and profile isolation checks.
- The desktop forks under `vendor/` were removed. Explain any vendoring change in the commit body.

## Where a change lives

| Change | Entry points |
|---|---|
| macOS menu bar and local status | `macos/`, `crates/teams-mcp/src/control.rs` and `scripts/package-teams-mcp.py` |
| Commands, live tools and permissions | `crates/teams-mcp/src/` and `crates/teams-mcp/README.md` |
| MCP stdio and demo | `crates/mcp/src/stdio.rs` and `crates/mcp/src/tools.rs` |
| Login and session | `crates/teams-mcp/src/web.rs`, `crates/browser/src/`, `crates/session/src/` |
| Microsoft APIs | `crates/graph/src/`, `crates/chatsvc/src/` and `docs/research/internal-endpoints.md` |
| Shared models, message processing and storage | `crates/core/src/` and `crates/store/src/` |
| CI and local releases | `.github/workflows/test.yml`, `Taskfile.yml`, `scripts/package-teams-mcp.py`, `scripts/prepare_release.py`, `CI-PLAN.md` and `RELEASE-PLAN.md` |

## Before the PR leaves draft

Do this without being asked, before you mark the PR ready for review. Leave it a draft until every item below is in the description. The PR template's HTML comments do not count: a section that is only a comment is empty. The PR gate check enforces the same list (CONTRIBUTING.md, "When a PR is ready for review"). `gate: no visual` and `gate: skip` are for maintainers only.

The body has `## Summary`, `## AI model`, `## Tests` and `## Review`, plus `## Problem` when item 2 applies and `## Screenshot` when item 4 applies.

1. Commit, run `git fetch origin`, and get at least two independent reviews of `git diff origin/main...HEAD`. A reviewer must not have written the change: a fresh agent session, a subagent, or a review command such as `/code-review` or `/review` (on Copilot, a Copilot code review on the draft PR counts as one). Fix or answer every valid finding. In `## Review`, write one line per review (what ran it), then one line per finding: fixed, or not fixed and why.
2. No `Closes` / `Fixes` / `Resolves` plus `#n` or an issue URL on this repo: write `## Problem` (at least 80 characters). Say what is wrong or missing, when a user hits it (steps or when/then), and what should happen instead. Write `Closes #123` only when that issue exists.
3. A `feat` PR needs an issue labelled `status: accepted`. A maintainer sets that label. Do not add it yourself. Without it, do not mark the PR ready: say so.
4. A change under `crates/app/src/views/`, `settings/`, `components/`, `widgets/`, a `crates/app/src/*_view.rs` file, or `locales/` needs a screenshot in the body, taken with synthetic demo data. No visible change: tick `- [x] No visible change` and say why. Never a real account.
5. In `## Tests`, say what ran and what did not. A change under `crates/` or `vendor/` names the app version and the OS where you tested (`Tested: 0.9.0 on macOS`). If the diff touches Windows-only code, say whether you built it on Windows. A bug report names the same version and OS where it happens.
6. Scope: no planning folders in the diff (`openspec/`, `.specify/`, `.kiro/`). A `vendor/` change says why in the summary.
7. At most 5 open PRs, drafts included.
8. Title: `type(scope): message`. Type is one of `feat fix perf refactor docs test chore ci build`, the scope is lowercase, no emoji. Write it from the user's view. It becomes the release note line.
9. Run `python3 .github/scripts/pr_gate.py --dry-run <PR number>`. It must print "ready for review". Only then mark the PR ready.
