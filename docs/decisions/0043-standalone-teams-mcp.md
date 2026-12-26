---
status: superseded
date: 2026-12-15
superseded-by: 0082-http-only.md
---

# ADR 0043 — Run Teams MCP on demand over stdio

[ADR 0082](0082-http-only.md) replaces the stdio process model. Keep
on-demand reads and owner review outside MCP.
[ADR 0086](0086-menu-silent-resume.md) adds two ways the menu can
verify a saved sign-in, on launch and when the network returns.

## Context

This fork needs access to Teams chats, channel threads and Activity without a running desktop client. The current HTTP server reads cached history and delegates delivery to a GPUI observer.

A shared HTTP service would let multiple clients use one browser session. It would also require a listener, client credentials and a separate process lifecycle. Local MCP clients can already launch and supervise a subprocess.

## Decision

Have the client launch `teams-mcp stdio --profile work` using [MCP stdio](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio). Serve the existing tool router directly over JSON-RPC. Reserve stdout for the protocol. One subprocess handles multiple requests and holds an exclusive lock on its profile. On EOF, stop the event stream and managed browser, release the lock and exit.

Startup, tool discovery and `session_status` are local. Open the [Teams Web session](0044-mcp-browser-session.md) on explicit sign-in or the first authorized request for remote data. Fetch only the required data over HTTPS. Read Activity on demand. Subscribe to live events only while a client explicitly waits for them.

Keep the message cache in memory and persist a bounded record of write outcomes without message bodies. Keep owner review outside MCP and enabled by default, following [ADR 0007](0007-local-agent-clis-beside-copilot.md). Never resend an interrupted write on startup.

## Consequences

There is no MCP HTTP listener or continuously running service. A second client needs a separate profile while the first is running. Local access depends on OS permissions and the profile policy. A client can retrieve available history after a gap, but must refresh its view after an interrupted subscription. See the [migration plan](../../MCP-PLAN.md) for release criteria.
