---
status: proposed
date: 2026-12-16
superseded-by:
---

# ADR 0050 — Bound search checks per page and explain gaps per wait

## Context

Small [remote searches](../../crates/teams-mcp/src/requests/search.rs) could
trigger a full 25-candidate page, repeated membership scans and a separate
browser round trip for each chat. A fresh [wait](../../crates/teams-mcp/src/manager/events.rs)
could also request a refresh without explaining why. The Teams Web check
observed a Trouter loss signal before registration finished.

## Decision

Use the smaller of the requested limit and the existing Teams page size.
Bound the first page's top results to the same size. Advance by the requested
remote size even when filters discard hits. Apply the local grants and
message filters first. Check each distinct chat and scan joined teams once
per remote page. Group up to six GETs, matching the tab's concurrency limit.
Keep the service ranking. Validate each chat ID, visibility and history
cutoff before publishing any results. Reject malformed batch lengths.
Only opt-in remote diagnostics expose the time spent on the query and each
kind of verification.

Keep the [temporary listener](0047-mcp-activity-and-events.md) and its
refresh contract. Remember the most recent journal generation for each
fixed cause. Each wait records its own starting position, generation and
connection state. A stale input cursor and a later service warning can
both apply. The observer acknowledges loss frames, including those received
during registration, and discards service tags before crossing into Rust.

## Consequences

No background work, durable directory cache or account traces are needed.
Small filtered pages can be empty, so clients must follow the cursor.
A later remote page checks membership again. A new wait can require a
refresh even if it delivers a valid event. The warning cannot identify
which conversations, if any, missed changes.

The [read-only check](../../scripts/check-teams-mcp-reads.py) measures
both modes and distinguishes a fresh wait from a stale continuation. The
[search](../../crates/teams-mcp/src/browser_session/search.rs) and
[listener](../../crates/teams-mcp/src/browser_session/events.rs) fixtures
use synthetic accounts for failures and overlapping requests.
