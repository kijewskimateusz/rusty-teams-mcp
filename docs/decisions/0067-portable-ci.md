---
status: superseded
date: 2026-12-23
superseded-by: 0071-pr-checks.md
---

# ADR 0067 — Require portable checks on Ubuntu and run native tests locally

Superseded by [ADR 0071](0071-pr-checks.md), which keeps the seven suites
and requires a separate result for the pull request itself.
[ADR 0084](0084-offline-transport-checks.md) replaces the stdio
integration checks with synthetic HTTP and private helper checks.
The Linux executable remains test-only.

## Context

[ADR 0056](0056-apple-silicon-only.md) put all server tests on Apple
Silicon. When GitHub has no Mac available, reviewers wait even for synthetic
tests of conversation scope and owner approval. The same delay can hide a
regression on `main` ([issue #23](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/23)).

## Decision

Use GitHub-hosted Ubuntu runners for every pull request and push to `main`.
Report seven independent results. A failure in one suite leaves the
others running.

| Check | Coverage |
|---|---|
| Rust tests | Portable workspace tests |
| Security & permissions | Conversation scope and required owner approval on the server's actual read and write paths, using synthetic data |
| Integration tests | Portable tests that start the server as a separate process |
| Formatting & dependencies | Rust formatting and the server workspace dependency boundary |
| Release automation tests | Offline tests of the Taskfile with a simulated GitHub CLI |
| JavaScript tests | Event observer and file transfer fixtures |
| PR gate tests | Tests of the pull request rules |

Require one aggregate check, `Required CI`, before merging into `main`.
It passes only when all seven checks pass. Enable the branch rule after
the workflow reports that check. The [local publisher](0068-local-release.md)
runs independently of GitHub Actions.

Allow a Linux executable only in an explicit test mode. The integration
tests need a running server to exercise stdio, HTTP and the CLI. Keep
ordinary Linux builds blocked and exclude the test executable from
distribution. Keep macOS-specific cases in the native suite.

Contributors can run the [native suite](../../Taskfile.yml)
locally on any working branch. Review known native failures for the same
revision before merging. Keep macOS on Apple Silicon as the sole supported
platform, with the installed browser, private Chromium pipe and same-user
owner socket. Require local [native verification](../../GLOSSARY.md#release-verification)
before [releasing a package](0068-local-release.md).

## Consequences

GitHub Actions needs only Ubuntu runners. A passing `Required CI` covers
portable checks alone. A regression in the Swift menu or macOS profile
locking may go undetected until someone tests the branch locally or
prepares a release.
