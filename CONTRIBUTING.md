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
| Report only what ran | Say what you tested and what you could not run. No "works" without a run. A change under `crates/` or `vendor/` names the app version and the OS (`Tested: 0.9.0 on macOS`). A bug report names the same version and OS where it happens. |
| Keep it short | A summary of a few sentences. Long generated descriptions get sent back. |
| No real data | Nothing from a real Teams account in code, tests, logs or screenshots: no names, chats, ids or tokens. Use `--demo`. |

## Pull requests

- One topic per pull request. No unrelated refactors, no formatting of files you did not change.
- Fill in the template. The PR gate below checks it.
- CI runs [seven independent checks](#portable-checks) on Ubuntu for every pull request and push to `main`. Include the tested SHA with local results from Apple Silicon.
- Commit and PR title format: `type(scope): message`, with `type` one of `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `chore`, `ci`, `build`, a lowercase scope and no emoji.
- GitHub uses PR titles in generated release notes. Describe the change from the user’s point of view, e.g. `fix(chat): keep replies in the selected thread`. See the [release guide](RELEASE-PLAN.md).
- Rebase on `main` instead of merging it in. Answer actionable review comments or say that you will not.

## When a PR is ready for review

A bot check (`PR gate`) runs on every PR that is not a draft. Until it passes, the PR gets `status: needs info`, a comment that lists what is missing, and goes back to draft. It updates on every edit and push. A PR that stays `status: needs info` for 14 days is closed and can be reopened any time.

| Gate | Rule |
|---|---|
| Title | `type(scope): message`, from the user's view |
| Template | Summary, AI model, Tests and Review filled in, not just the hints |
| Problem | No `Closes #123`: a Problem section says what is wrong or missing, when a user hits it (steps or when/then) and what should happen instead |
| Issue first | A `feat` PR links an issue labelled `status: accepted` |
| Screenshot | A change to UI code (`crates/app/src/views/`, `settings/`, `components/`, `widgets/`, `*_view.rs`, `locales/`) shows the changed area with demo data, or ticks "No visible change" with a reason |
| Tests | What ran and what did not. A change under `crates/` or `vendor/` names the app version and the OS (`Tested: 0.9.0 on macOS`). A change to Windows-only code says whether it was built on Windows |
| Review | At least two independent reviews, each finding fixed or answered |
| Scope | No planning folders (`openspec/`, `.specify/`, `.kiro/`). A change to `vendor/` says why in the description |
| Open PRs | At most 5 open PRs, drafts included |

A PR that passes gets `status: needs review` and goes into the review queue. `gate: no visual` and `gate: skip` are for maintainers only.

## Build and test

Follow the [server build instructions](README.md#build-and-test-from-source) on a Mac with Apple Silicon. Run `cargo test --locked -p <package> <module>` for the modules you change. For workspace and packaging changes run `task test`. It uses cached dependencies. Keep account tests separate, with explicit grants and a disposable profile.

The active workspace is listed in [Cargo.toml](Cargo.toml). The server demo runs with `cargo run --locked -p teams-mcp -- stdio --demo`. The client communicates over standard streams, so keep stdout free of unrelated output.

### Portable checks

[`Required CI`](.github/workflows/test.yml) passes when all seven Ubuntu
jobs succeed. The [PR gate](.github/workflows/pr-gate.yml) separately
checks the description and review requirements. Record any known native
failure before merging. Use `task build REF=<commit>` on a
Mac with Apple Silicon to verify Swift, macOS integration and the DMG.

To reproduce the Ubuntu jobs, use stable Rust with rustfmt, a C compiler,
Git, Python 3.11.4+ and Node.js 22. The release automation suite also needs
[Task](https://taskfile.dev/docs/installation) 3.48+. It runs the actual
[Taskfile](Taskfile.yml) with a local GitHub CLI double. Start with a fresh staging directory.

```bash
python3 -B scripts/package-teams-mcp.py --stage standalone
(cd standalone && cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')")
scripts/test-portable.sh rust standalone
scripts/test-portable.sh security standalone
scripts/test-portable.sh integration standalone
scripts/test-portable.sh formatting standalone
python3 -B -m unittest discover -s scripts
node --test crates/chatsvc/tests/trouter_observer.mjs crates/session/tests/file_transfer.mjs
python3 -B -m unittest discover -s .github/scripts
```

The script sets `TEAMS_MCP_LINUX_TESTS=1` for its own Linux debug builds.
The integration job also checks that a normal build stays blocked after
the test build. Linux is unsupported for deployment. Maintainers can
require `Required CI` on `main` once the first run has reported that name.

## Code

- Small modules, full variable names (`request_id`, not `rid`).
- Comments only where the code cannot show the reason: ordering, timing, a workaround for outside behaviour.
- Every non-Graph endpoint sits behind its own named module.

## Testing with a real account

Use your own account or a test tenant and follow the table in [GUARDRAILS.md](GUARDRAILS.md#testing-with-a-real-account). Clean up afterwards.
