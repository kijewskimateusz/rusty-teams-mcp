---
status: superseded
date: 2026-12-15
superseded-by: 0082-http-only.md
---

# ADR 0044 — Use the signed-in Teams Web tab for MCP requests

[ADR 0082](0082-http-only.md) replaces command-line sign-in and the
client-bound browser lifetime. The menu manages the same isolated
Teams Web session across client connections.

## Context

Some organizations allow Teams Web but restrict new application registrations. A registered Graph client can also open a browser for sign-in and would still require its own Entra registration. Rusty Teams already signs in through a [dedicated browser profile](0003-sign-in-through-a-browser-session.md). For work accounts, [Session](../../crates/session/src/session.rs) normally sends eligible requests from Rust using short-lived access tokens. The browser can also issue requests itself.

## Decision

Use the isolated Teams Web profile for interactive sign-in and perform Microsoft API requests in that tab. Set `native_http = false` and independently disable native transport for [optional live events](../../crates/chatsvc/src/realtime/mod.rs). Keep credentials out of MCP and the native HTTP client. Respect [Conditional Access](https://learn.microsoft.com/en-us/entra/identity/conditional-access/concept-conditional-access-conditions) and report blocked features without switching transports or accounts.

Let Microsoft and the browser determine [session persistence](https://learn.microsoft.com/en-us/entra/identity/conditional-access/concept-session-lifetime). Omit the desktop client's [cookie lifetime override](../../crates/session/src/msal_key.rs), including on browser shutdown. Verify the account and organization on every resume. When sign-in is required again, the owner can run `teams-mcp login --profile work` while the [stdio process](0043-standalone-teams-mcp.md) is active. Keep that browser instance alive for the connection if closing it would end the session.

## Consequences

The fork needs no separate Entra application registration. It still depends on Teams Web internals and organizational approval for this use. A dedicated profile may lack required device integration. The upstream [browser code](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/browser/src/browser.rs) restarts the browser to enter headless mode. Test hiding the window without a restart, session renewal, policy denials and a first read from an empty cache before claiming support on a platform.
