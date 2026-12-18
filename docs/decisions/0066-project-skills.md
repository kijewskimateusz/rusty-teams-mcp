---
status: proposed
date: 2026-12-18
superseded-by:
---

# ADR 0066 — Keep agent skills and project rules separate

## Context

The engineering skills have defaults for ADRs, debugging and review that
conflict with this fork's rules. Editing installed copies would make a
fresh install from the lockfile lose those changes.

## Decision

Pin the eight selected [Matt Pocock skills](https://github.com/mattpocock/skills)
in the [lockfile](../../skills-lock.json). Git ignores the local copies in
`.agents/skills/`.
Keep overrides in [AGENTS.md](../../AGENTS.md#agent-skills), which
[CLAUDE.md](../../CLAUDE.md) already imports. Both agents use the same
[domain guide](../agents/domain.md) and [issue tracker](../agents/issue-tracker.md).

## Consequences

Each fresh checkout needs a local install using the
[restore command](../../AGENTS.md#agent-skills). When upgrading, review the
changed instructions against the project rules and commit the updated lockfile.
