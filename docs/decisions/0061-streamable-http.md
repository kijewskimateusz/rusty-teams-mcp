---
status: superseded
date: 2026-12-17
superseded-by: 0083-server-startup.md
---

# ADR 0061 — Offer Streamable HTTP on loopback

[ADR 0082](0082-http-only.md) makes HTTP the only MCP transport.
[ADR 0083](0083-server-startup.md) replaces the manual start rule.
The loopback and authentication rules below still apply.

## Context

Some MCP clients accept only a URL. The [original Rusty Teams server](https://github.com/danieldaeschle/rusty-teams/tree/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/mcp/src)
offered local HTTP with Bearer authentication. This fork needs that connection
option alongside [stdio](0060-menu-server-start.md) while preserving the
[single Teams session](0059-single-session.md) and its owner controls.

## Decision

Start the [Streamable HTTP transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
only on an explicit menu or CLI action. Use Hyper and the rmcp service on
`127.0.0.1`, default port 40615. Check Host and any Origin against the local
addresses and port. Require one Bearer header on every `/mcp` request, compare
the token in constant time and remove the header before handing off to rmcp.
The only anonymous endpoint is a static local health check.

Generate 32 random bytes on the first token request or HTTP start. Save the
hex token and port atomically in a separate owner-only file. The menu obtains
the token through a dedicated helper pipe on demand. Status reports the port.
On rotation cancel the old service, invalidate temporary approvals and pending
reviews and replace the MCP session table. Logout stops HTTP and deletes the file.

## Consequences

The existing profile lock allows one active transport. HTTP clients can share
the server and all receive the same grants. Only give the token to clients
trusted with those grants. HTTP stays up between requests until the owner stops
it or the launching menu exits. Owner commands still use the private Unix
socket. Both transports use the same live tools and browser isolation.
The offline demo remains independent on stdio.
