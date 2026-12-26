---
status: superseded
date: 2026-12-16
superseded-by: 0087-review-exceptions.md
---

# ADR 0052 — Bind forwards and file transfers to reviewed destinations

[ADR 0087](0087-review-exceptions.md#changes-during-a-request) narrows
invalidation to work that loses required access. Removing a review
exception returns affected automatic transfers to review before dispatch.
Source, destination, recipient and file checks still apply.

## Context

The [native client](../../crates/core/src/message_actions.rs) forwards
messages selected by a person. An MCP client can combine readable sources
and destinations programmatically. A chat file also creates an item in
OneDrive, grants access and publishes a reference. These operations can
succeed or fail independently. Channel files use the channel folder.

## Decision

Use the [existing review and journal](0048-mcp-reviewed-writes.md).
Check both the readable source and a separate `forward` grant on the
destination. Bind the selected messages, their versions, recipients and
comment to the review. Send one ordered batch to one target and require
one matching result. For a notes alias, check the exact new message in
`48:notes`. Never read a destination supplied only by the service response.
Persist the client message ID before dispatch so a missing response can
be reconciled without resending. A policy change invalidates pending work.

Require independent `upload` and `download` grants per conversation.
Accept one plain name and Base64 data for an upload. Check the recipients
and storage location again before publication. Use a new drive item with
conflict behavior `fail` and restrict chat invitations to read access.
Check the attachment identity on readback. A download takes an opaque
reference bound to a specific message version. Validate the share and
temporary URLs, stream at most 512 KiB of content and omit credentials and
redirects on temporary URLs. This leaves room for Base64 in a 1 MiB result.

## Consequences

The [transfer code](../../crates/teams-mcp/src/requests/changes/transfer.rs)
can remove an unchanged new item after a definite rejection using its ETag.
If the outcome is uncertain, it preserves the file and reports that it may
remain. The journal stores hashes and identifiers. The MCP client can retain
the bytes sent through it. Larger files and local filesystem operations
remain outside these tools.
