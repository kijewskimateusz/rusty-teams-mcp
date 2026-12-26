---
status: superseded
date: 2026-12-15
superseded-by: 0082-http-only.md
---

# ADR 0045 — Keep browser control private to the MCP process

[ADR 0082](0082-http-only.md) replaces the separate-profile requirement
for additional clients. The browser stays isolated and its control pipe
remains private to the helper.

## Context

[Teams Web sign-in](0044-mcp-browser-session.md) can expire when the browser
closes. The desktop transport restarts Chromium to enter headless mode and
supports reconnecting over a local port. An MCP process needs to keep the
interactive browser alive when requested, ensure it controls its own profile
and stop when the client closes stdin.

## Decision

Lock a private, named profile for the lifetime of the process. On Unix,
[launch Chromium](../../crates/browser/src/isolated.rs) with an inherited
DevTools pipe. Start a silent resume headless. For interactive login, minimize
the verified window in place. On Windows, give the [WebView2 host](https://github.com/kijewskimateusz/rusty-teams-mcp/blob/ddf9624fd5a566f55491d5098f8ad7e5a415e119/crates/webview/src/host.rs)
the server's Tokio runtime and explicit commands for hiding and closing the
window. Only the Teams Web origin or its supported proxy can run a page
operation. The server never attaches to an existing browser.

While stdio owns the profile, [terminal commands](../../crates/teams-mcp/src/control.rs)
reach it over a Unix socket or local Windows named pipe. Both ends check the
OS user. This connection only handles sign-in, replacing chat permissions and
local logout. The MCP client receives read tools. Check the bound user and
home organization before releasing a page, and revoke grants on a mismatch.

## Consequences

The OS account is the trust boundary. Protect the profile directory and run
only trusted software as its owner. A second MCP client needs a separate
profile. Browser traffic can continue independently of the server. A blocked
browser, unsupported policy or expired session may require owner intervention.
Testing one browser does not establish support for other platforms.
