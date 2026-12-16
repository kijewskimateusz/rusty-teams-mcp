---
status: proposed
date: 2026-12-15
superseded-by:
---

# ADR 0046 — Read Teams history on demand and scope replies to their post

## Context

The [standalone server](0043-standalone-teams-mcp.md) starts with no
conversation database. A caller may open a post by ID before listing any
channels. An expanded channel page can omit replies, two posts can have
replies with the same ID, and a timestamp alone can skip messages at a page
boundary. A local search must describe how much of the account it covers.

## Decision

Keep the [Teams Web session](0044-mcp-browser-session.md). Authorize the
requested chat or channel locally before launching a browser. Resolve team
membership through the directory. Use the existing chat listing, message
window, Graph and Substrate adapters directly from the
[request handlers](../../crates/teams-mcp/src/requests.rs). Only the terminal
owner can grant access. Check the bound identity before and after each
online read. Keep credentials and service continuations inside the process.

Fetch a channel post by ID and then page its replies independently. Use the
parent ID in reply targets and the empty scope for posts and chat messages.
[Migration 39](../../crates/store/src/migrations/0039_reply_scope.sql) gives
messages and FTS keys the same identity. Order local pages by time and ID,
then by conversation and reply scope when applicable. Reject ambiguous
point reads. Invalidate buffered results on observed deletions.

Keep FTS and [cursor state](../../crates/teams-mcp/src/requests/paging.rs)
in memory. A cursor binds a random handle to the request, filters, service
continuation, seen IDs and unreturned rows for one profile generation.
Expire it after 15 minutes or earlier on eviction. Return a partial result
with a warning for a gap. Report a remote search failure as an error.
Explicit local search requires a verified session and reports limited
coverage. Restart, loss of access and account changes discard the index.

## Consequences

There is no scheduled history sync. A new process can fetch a previously
unseen thread. It cannot resume an old cursor. Directory lookups and
rechecking a post can cost extra requests. Recent messages are ordered
within each bounded batch, and the result identifies the conversations
checked. A local index can lag Teams until another call observes a change.

The [synthetic history tests](../../crates/teams-mcp/src/browser_session/history.rs)
cover continuation validation, gaps, permission changes and long threads.
The [store tests](../../crates/store/tests/store.rs) exercise a version 38
upgrade and independent indexing and deletion of duplicate reply IDs.
