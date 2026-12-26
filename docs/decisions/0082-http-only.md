---
status: proposed
date: 2026-12-25
---

# ADR 0082 — Use local Streamable HTTP for every MCP client

## Context

Two [T3 Code threads](../../ISSUE-19.md) can start separate stdio
processes. Only one can hold the profile lock.
The [menu relay](0060-menu-server-start.md) also stops accepting clients
after the first connection. Supporting more clients over stdio would
require keeping the server alive independently of the first process.

[Streamable HTTP](0061-streamable-http.md) already supports independent
MCP sessions with the same tools, permissions and owner review. Keeping
stdio just for the six offline demo tools would still leave a second
transport and a separate tool catalog to maintain.

## Decision

Use the menu app's local Streamable HTTP server for all MCP clients.
Remove both `teams-mcp stdio` and `teams-mcp stdio --demo`, the menu
relay, the demo tool catalog and their transport dependencies. Retired
commands follow the CLI's ordinary unknown-command handling. Keep
synthetic Teams data in tests.

Keep the loopback binding, Host and Origin checks, Bearer authentication
and token rotation from [ADR 0061](0061-streamable-http.md). Keep the
menu's private helper pipes and owner socket. Only the private owner
channel can change grants or approve a write.

Each client can connect, disconnect and reconnect independently. Clients
share [one Teams session](0059-single-session.md), one set of grants and
one operation journal per installation. A client can read while another
waits for an event or approval. Different operations on the Teams Web tab
can still run in sequence.

Let rmcp handle transport interruptions, resumption and expiry of
abandoned sessions. A dropped HTTP stream can be temporary. Ending an
MCP session ends only its own waits. The server stays up even after the
last client leaves. A pending proposal keeps its original deadline
and still requires the owner's decision. Never track T3 Code processes
or replay a write on reconnect.

If a running server loses Teams verification, keep HTTP available and
block access to Teams data. Expire unsent operations. After the owner
verifies the same account and organization, clients can resume without
restarting the server. Keep the existing rules for revocation and
[interrupted delivery](0048-mcp-reviewed-writes.md).

## Consequences

Clients that used a command must switch once to the local URL and Bearer
token. Clients that only support stdio lose access. The README explains
[T3 Code setup](../../README.md#t3-code).

In **Client Setup**, replace the transport picker and command-copy actions
with the port, **Copy URL**, a masked token with reveal and **Copy Token**,
and the `Authorization: Bearer <token>` example. Keep confirmation for
**Regenerate…**.

The menu app must be running. The [server startup preference](0083-server-startup.md)
lets the owner restore the server on later app launches.

This replaces the client launch model in [ADR 0043](0043-standalone-teams-mcp.md),
the stdio demo in [ADR 0049](0049-server-workspace-and-packaging.md) and
the attachment rules in [ADR 0060](0060-menu-server-start.md).
It also replaces the separate-profile rule in
[ADR 0045](0045-isolated-browser-control.md) and the one-client limit in
[ADR 0059](0059-single-session.md).
[ADR 0084](0084-offline-transport-checks.md) covers offline verification.

[ADR 0091](0091-feedback-access.md) restricts feedback to callers with
the operation's feedback key and current access. Ordinary status remains
shared across authorized sessions. Disconnecting leaves proposals intact.
