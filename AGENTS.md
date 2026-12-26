# AGENTS.md

teams-mcp is a local Rust MCP server for Microsoft Teams. It uses local Streamable HTTP and one isolated Teams Web session.

## Read first

- `GUARDRAILS.md`: where the app must match Teams and where it may differ. It wins over everything else.
- `CONTRIBUTING.md` before you start: scope, when to open an issue first, PR rules.

## Agent skills

To restore the local skills from `skills-lock.json` in a fresh checkout, run `npx --yes skills@1.12.2 install --frozen-lockfile -a codex`.

These project rules override the defaults in `.agents/skills/`. Pass the relevant rules to every reviewer and subagent. When a skill calls another skill and your agent has no Skill tool, read and follow `.agents/skills/<name>/SKILL.md`.

- Use the shared [glossary](GLOSSARY.md) and [domain guide](docs/agents/domain.md). For `grill-with-docs`, `domain-modeling` and architecture work, record decisions only in `docs/decisions/`. Mark replaced records as superseded and link to their successors. Never delete them or create `docs/adr/`.
- When a new ADR partially replaces or extends an earlier decision, link to it from the earlier record and its index entry. Explain which rules change and which remain in effect. Preserve the original rationale and existing successor links.
- Use [GitHub Issues for this fork](docs/agents/issue-tracker.md). The tracker is already configured. Before implementing a feature, verify that a maintainer applied `status: accepted` to its issue. Never grant that label yourself.
- For `diagnosing-bugs` and `tdd`, use synthetic fixtures. Never request, capture or replay a real account's traffic, HAR, logs or screenshots, even with secrets redacted. Test writes with `cargo test --locked -p teams-mcp --lib browser_session::changes::`.
- For `code-review` before a PR leaves draft, use the [review rules below](#before-the-pr-leaves-draft) and the [tracker guide](docs/agents/issue-tracker.md#review). Both reviewers must examine the committed diff even when there is no spec.

## Commands

| Task | Command |
|---|---|
| Test HTTP with synthetic Teams data | `cargo test --locked -p teams-mcp --lib browser_session::menu::` |
| Format | `cargo fmt -p <package>`, never `cargo fmt --all` |
| Test a changed module | `cargo test --locked -p <package> <module>`. Use the name from the crate manifest. The package for `crates/core` is `teams-core`. |
| Native workspace checks | `task test` with Task 3.48+ and cached dependencies. Add `TAG=nightly` for the separate installation |
| Portable Rust checks on Ubuntu | `scripts/test-portable.sh <rust\|security\|integration\|formatting\|clippy>` after [staging and fetching dependencies](CONTRIBUTING.md#portable-checks) |
| Test PR validation and CI reporting | `python3 -B -m unittest discover -s .github/scripts` and `actionlint` |
| Test release automation offline | `python3 -B -m unittest discover -s scripts` with Task 3.48+ |
| Validate a native package | `task build REF=<commit>` for a commit. For local edits, run `task package` |

The only supported platform is macOS on Apple Silicon. Use native Rust (`aarch64-apple-darwin`). GitHub Actions runs nine required suites on Ubuntu. The Linux server executable is for tests only. `Required CI` covers portable checks. Record native verification separately for the tested commit.

## Rules

- If a commit relates to a GitHub issue, end its message with `Resolves #123` using the actual issue number.
- No data from a real Teams account in code, tests, logs or screenshots. Use synthetic fixtures.
- Testing on a real account follows the table in `GUARDRAILS.md`: nothing to other people without the account owner's yes, clean up afterwards.
- Teams behaviour you copy needs a source. `docs/research/` is local and may be missing. Name the source in the PR (Teams docs, a screenshot, the web client). If you have none, ask in the issue.
- Test owner controls through the macOS menu and private Rust helper with an isolated synthetic profile. Keep permission edits and write decisions out of MCP.
- Keep owner credentials out of MCP and logs. Preserve the owner approval, conversation scope and profile isolation checks.
- The desktop forks under `vendor/` were removed. Explain any vendoring change in the commit body.

## Where a change lives

| Change | Entry points |
|---|---|
| macOS menu bar and local status | `macos/`, `crates/teams-mcp/src/control.rs` and `scripts/package-teams-mcp.py` |
| Commands, live tools and permissions | `crates/teams-mcp/src/` and `crates/teams-mcp/README.md` |
| Streamable HTTP and live tools | `crates/teams-mcp/src/http.rs` and `crates/teams-mcp/src/tools.rs` |
| Login and session | `crates/teams-mcp/src/web.rs`, `crates/browser/src/`, `crates/session/src/` |
| Microsoft APIs | `crates/graph/src/`, `crates/chatsvc/src/` and `docs/research/internal-endpoints.md` |
| Shared models, message processing and storage | `crates/core/src/` and `crates/store/src/` |
| CI and local releases | `.github/workflows/test.yml`, `Taskfile.yml`, `scripts/package-teams-mcp.py`, `scripts/prepare_release.py`, `CI-PLAN.md` and `RELEASE-PLAN.md` |

## Before the PR leaves draft

Do this without being asked. Keep the PR in draft until the checklist is complete.
Use the [template](.github/pull_request_template.md) and [contribution rules](CONTRIBUTING.md#when-a-pr-is-ready-for-review).
HTML hints do not count as content.

1. Commit, run `git fetch origin` and get two independent reviews of the same
   `git diff origin/main...HEAD`. Use reviewers who did not write the change,
   such as fresh agent sessions, subagents or independent review commands.
   Both reviewers must check changes to CI or validation rules. In `## Review`,
   use one top-level bullet per review. Identify the reviewer and indent
   findings under it. Record the fix or explain why you left each finding open.
2. In `## Summary`, describe the problem and the change.
3. In `## AI model`, name the tool and model, or write `None`. In `## Tests`,
   list checks run and omitted. Give the app version, macOS version and SHA
   for native results, or say you did not run native checks.
4. Production `macos/*.swift` changes need `## Screenshot`. Embed a synthetic
   demo image or write `- [x] No visible change` with a reason on the same line.
   Check other files for visible changes too. Never use a real account.
5. Keep `openspec/`, `.specify/` and `.kiro/` out of the diff. Explain any
   `vendor/` change in the summary as well as in the commit body.
6. Count drafts toward the limit of five open PRs. Use Conventional Commits
   with optional lowercase scope for commits and PR titles, for example
   `fix: preserve message order` or `fix(chat): preserve message order`.
   Write PR titles from the user's perspective for release notes.
7. Run `python3 .github/scripts/pr_gate.py --dry-run <PR number>`. It must
   report `ready for review`. The read-only `PR validation` check covers
   description structure and paths. Reviewers verify the content, feature
   acceptance, titles and review independence. See
   [missing checks](CONTRIBUTING.md#missing-checks) if a run never starts.
