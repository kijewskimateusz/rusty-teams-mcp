---
status: proposed
date: 2026-12-23
superseded-by:
---

# ADR 0068 — Publish from a local Apple Silicon Mac with one command

## Context

Under [ADR 0057](0057-release-draft-verification.md), a maintainer with
a Mac must still wait for GitHub to allocate a Mac for tests and another
for packaging. [ADR 0055](0055-release-approval.md) also requires a
maintainer to return to GitHub to publish the prepared draft.

## Decision

A maintainer starts publication with `task publish TAG=…`. Pushing a tag
alone triggers no workflow. Drop the preview and dry-run modes.

Keep the order of operations in [Taskfile.yml](../../Taskfile.yml).
Use Task's own conditions and cleanup with individual Git, Cargo, Swift,
macOS and [GitHub CLI](https://cli.github.com/manual/gh_api) commands.
Keep every GitHub write visible in the Taskfile. Use Python for metadata,
release notes and checks that need structured data or an MCP exchange.
Run the same `test` and `package` tasks for `task build` and `task publish`.
Keep GitHub token variables out of the child processes that build and test
the selected source.

Resolve the selected source to one commit at the start. Use a clean copy
of that commit for the [native suite](../../Taskfile.yml),
the release build with native `aarch64-apple-darwin` Rust and the package
checks. Local builds can use any branch, tag or commit. Keep the revision fixed
even if the branch moves while the build runs.

Allow publication from any branch, tag or commit available in the target GitHub
repository. Require local native verification for every release. The
publisher never queries or waits for GitHub Actions results.
[Required CI](0067-portable-ci.md) governs merges into `main` only.

For versioned releases, match the tag to the Cargo version and verify
the app and server versions. Mark all 0.x releases and all `-rc.N`
versions as pre-releases. Starting at 1.0.0, a plain `vX.Y.Z` release
is stable.

Publish at most one [nightly](0070-nightly-installation.md) per full commit
ID, on demand, as a pre-release. Leave the Cargo version unchanged. Use
the commit date and abbreviated ID in the tag, such as
`nightly-20261223-3c5b29b`. Check the full commit ID before returning an
existing verified nightly's URL, even when the command runs on another day.

Compute changes from the [changelog base](../../GLOSSARY.md#release-verification)
to the selected commit. Exclude the tag being published. Fall back to the
fork point if no such release exists. Group pull requests by label and
include direct commits.

Upload the [verified disk image](0069-release-dmg.md) to a temporary
GitHub draft. Check the uploaded bytes against the local SHA-256 before
publishing the release with its changelog. The maintainer has no separate
publication step.

### Retrying a publication

Keep existing Git tags fixed. GitHub [ignores the target commit when the
tag already exists](https://docs.github.com/en/rest/releases/releases#create-a-release).
Resolve the remote tag to its full commit ID, including for annotated tags.
Check before replacing a draft and again before publication.

| State on GitHub | Action |
|---|---|
| An unfinished draft has no Git tag yet | Replace the draft using the commit selected for this run, even if the branch moved. |
| The tag points to the selected commit and the release is missing or incomplete | Keep the tag. Create the release or replace the incomplete one, including its notes and assets. |
| The tag points to a different commit | Stop without changing the tag or release. For a numbered release, choose a new version. |
| A complete numbered release already exists | Keep the existing protection against overwriting a published version. |
| A verified nightly already exists for the same full commit ID | Return its URL. Keep the existing download. |

For each replacement, run the native suite again, build and verify a
fresh DMG and regenerate the notes before changing the old draft. Verify
the new upload before making it public. Keep no local recovery state.
This replaces the draft recovery procedure in
[ADR 0057](0057-release-draft-verification.md).

## Consequences

Native verification and the offline release tests require Task 3.48+.
Publication also requires GitHub CLI. The Ubuntu release tests run the
Taskfile with a local substitute for `gh`.

Maintainers can publish even when GitHub's runners are unavailable or a CI
job failed. A retry costs another local build, but needs no saved package
or recovery state. A branch may have moved since the previous attempt.
Select a commit explicitly to rebuild that exact revision.
