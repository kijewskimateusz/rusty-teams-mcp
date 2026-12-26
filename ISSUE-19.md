# Use Teams from multiple T3 Code threads at the same time

Implementation specification for [#19](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/19).
For setup, see [T3 Code](README.md#t3-code). The decisions cover
[HTTP clients](docs/decisions/0082-http-only.md),
[server startup](docs/decisions/0083-server-startup.md) and
[offline checks](docs/decisions/0084-offline-transport-checks.md).

## User need

In one T3 Code thread I ask my assistant to send a message to Planning.
While it waits for my approval, I open another thread to catch up on
Announcements. I can read there before I make a decision. If I close the
first thread, I can still review its message in the menu. Tomorrow I want
to open Teams MCP and use both threads again without signing in twice.

Previously a second client launching the command could encounter `profile_in_use`.
The [menu relay](https://github.com/kijewskimateusz/rusty-teams-mcp/blob/e6df72d26910175e5c54ca8a6ec2fbfe2b1d0a33/crates/teams-mcp/src/control/menu.rs)
accepted one client at a time. [Streamable HTTP](crates/teams-mcp/src/http.rs) accepts
several clients with the same [live tools](crates/teams-mcp/src/tools.rs).
Make HTTP the only connection method and let the owner decide whether to
start the server on future app launches.

## Connect once per installation

1. Disable the old command in each client that launches it and close the
   sessions using it. Keep the existing Teams profile. Clients already
   using HTTP can keep their URL and token.
2. Open Teams MCP, verify the account and home organization, then choose
   **Start Server**. Leave the menu app running. Existing grants and the
   operation journal carry over.
3. In **Client Setup**, use **Copy URL** and **Copy Token**. Show a masked
   token with a reveal control and the example `Authorization: Bearer <token>`.
   Keep the token out of URLs, logs, status reports and prompts. Remove
   the transport picker, **Copy Path** and **Copy JSON**.
4. Configure one URL and secret header in T3 Code on the same Mac. Open
   new agent sessions. Other local Streamable HTTP clients work the same
   way. Clients that only launch commands need HTTP support to continue.

The app never rewrites client settings. Retire the public command, its
offline demo and the single-client relay. Old commands get the usual CLI
error for an unknown command. Keep synthetic fixtures for tests.

## What clients share

A thread here is a task in T3 Code. A client decides how to map tasks to
[MCP sessions](GLOSSARY.md#identity-and-access). In the examples below,
A and B are independent MCP sessions. One installation holds
one profile lock and uses one Teams Web tab, one set of grants, one review
queue and one operation journal. No client count or per-thread setup is
required. Numbered releases and Nightly remain independent.

| Event | Expected behavior |
|---|---|
| A waits in `wait_for_event` or `get_operation` with `wait_seconds` | B can finish a permitted read before A's wait ends. Requests that need the Teams tab can still run in sequence. |
| An HTTP stream breaks | Let rmcp handle resumption and expiry. A temporary interruption alone leaves the proposal unchanged. |
| A's MCP session ends or expires | End A's waits. Keep B connected and A's proposal in **Write Approvals** until the original deadline or an owner decision. The server stays up even with no clients. |
| The owner changes a grant | Enforce the new scope immediately in every session, notify clients when the tool list changes and check scope again at dispatch. Revoking required access expires affected unsent work. |
| The owner confirms **Regenerate…** | Keep the port and startup choice. Replace the token, disconnect old sessions and expire unsent operations. Update each client's secret before reconnecting. |
| Teams verification lapses while HTTP is running | Keep listening and retain connections where possible. Block Teams data and expire unsent work. Verify the same account and organization to resume access. |
| The server shuts down | Expire unsent work. Never restore approvals on restart. |
| Delivery was in progress when the connection failed | Check the original ID with `get_operation` after reconnecting. If the result is `unknown`, never resend automatically. |

Keep permission edits and review decisions in the private owner channel.
The [existing write policy](docs/decisions/0048-mcp-reviewed-writes.md)
still applies. This change adds no Teams endpoints or write capabilities.

## Launch, stop and recover

The [startup preference](docs/decisions/0083-server-startup.md) belongs to
one installation. Show the Teams sign-in state, the actual MCP server state
and what will happen on the next launch separately.

| Situation | What the owner sees and can do |
|---|---|
| First install or upgrade without a saved choice | **Stopped** even with an existing token. **Start Server** becomes available after verification. A successful start enables startup on future launches. |
| Local status unavailable at launch | Retry the local check for up to 10 seconds. After that, restore controls when status returns. With startup enabled, verify Teams if necessary and choose **Retry** manually. Keep the saved choice for the next launch. |
| App opens with startup enabled | **Waiting for Teams** while the app verifies the saved session. **Cancel Start** is available even offline or during sign-in. It turns startup off and prevents a late verification result from starting the server. |
| Verification succeeds with a pending start | Show **Starting…** and attempt one start with the saved port and token. Ignore duplicate status updates. |
| **Running** | **Stop Server** disconnects clients and turns startup off. Preserve the Teams sign-in. **Quit** closes the server and browser and releases the profile lock while keeping the saved choice. |
| Server stopped but the startup choice could not be saved | Keep the failed cancellation through unreadable settings. Once settings are readable, offer **Cancel Start** if startup is still enabled. Allow **Start Server** after verification. |
| **Couldn't start** | Show the reason, **Retry** and **Cancel Start**. A failed first start leaves startup off. A failed automatic start keeps it on until cancelled. A successful retry enables startup. |
| **Server stopped unexpectedly** while the menu app remains open | Keep the error visible. Let the owner verify again if needed, then **Retry**, or choose **Cancel Start**. An unreadable status alone means [status unavailable](docs/decisions/0076-menu-bar-readiness.md). |
| Confirmed **Remove connection…** | Clear the profile including HTTP settings and the startup choice. The next setup starts with the server off. |

An unexpected app exit preserves the choice for the next launch. Opening
the panel, polling status and connecting from T3 Code never start a server.
The owner manages login items in macOS. Coordinate verification with
[#22](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/22).
Verification alone leaves the server stopped when startup is off.

### Occupied port

Use the result of binding the listener. If the port is busy, show the
attempted port even if the panel was closed. Keep the last working port,
token and startup choice. Never retry in the background or pick another
port automatically. With Teams verified and the server stopped, the owner
can free the port or edit it in **Client Setup**. Accept ports 1 through 65535.
**Retry** uses the edited value. Reopening the panel during a start or
after any failed start restores the attempted port. Closing the panel
discards edits made since the last attempt. Save the port only on success,
retain the token and prompt the owner to update each client's URL if it changed.
[#42](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/42)
tracks the occupied-port case separately.

### Invalid HTTP settings

Block startup and explain the error. Never silently replace unreadable or
invalid settings with defaults. If a later read restores a saved request
to start, offer **Retry** and **Cancel Start** without starting HTTP.
While settings remain invalid, offer **Reset HTTP Settings…** in the
verified menu. Explain the effect before confirmation. Cancelling leaves
the file untouched. A confirmed reset leaves the server stopped, turns
startup off, creates a new token and restores port `40615` or `40616` for
Nightly. Preserve the Teams session, grants and operation journal. The
owner must start the server and update the clients.

## Implementation plan

Follow the [feature acceptance rule](docs/agents/issue-tracker.md#before-starting)
before implementing. Use isolated synthetic profiles throughout.

1. **Cover the current live contract over HTTP.** Replace the command
   dependency in the [integration tests](crates/teams-mcp/tests/common/mod.rs).
   Exercise two authenticated clients against [simulated Teams responses](crates/teams-mcp/src/browser_session/menu.rs).
   Preserve the live tool names, schemas, results, access filtering and
   change notifications. Keep checks for unverified profiles on the
   private helper channel.
2. **Separate server lifetime from sign-in.** In the [Rust helper](crates/teams-mcp/src/control.rs)
   and [HTTP settings](crates/teams-mcp/src/http/settings.rs), distinguish
   missing, legacy and damaged settings. Keep atomic owner-only storage,
   file ownership and link checks. Make stop, quit, logout and failed
   startup distinct. Reading or rotating a token must never enable startup.
3. **Connect the [menu](macos/) to those states.** Handle verification,
   cancellation, start results and helper exits even with the panel closed.
   Preserve errors across refreshes. Test manual recovery and HTTP setup
   through the private helper and [Swift tests](macos/Tests/MenuTests.swift).
4. **Remove the obsolete transport.** Delete its CLI and runtime paths,
   relay and demo catalog. Move `Access` and `MAX_BODY_BYTES` out of the
   [mcp crate](https://github.com/kijewskimateusz/rusty-teams-mcp/tree/e6df72d26910175e5c54ca8a6ec2fbfe2b1d0a33/crates/mcp)
   before retiring it. Remove `rmcp/transport-io`
   and update the manifests, lockfile and [tasks](Taskfile.yml). Preserve
   the private helper pipes and browser process handling.
5. **Replace release checks and migration guidance.** Update the
   [portable suite](scripts/test-portable.sh), [DMG check](scripts/package-teams-mcp.py),
   [release tests](scripts/test_release_checks.py) and [optional read check](scripts/check-teams-mcp-reads.py).
   Update client instructions, menu images, contributor guides, CI and
   release plans, templates and release notes in the same change.

## Acceptance criteria

- [x] Two authenticated MCP sessions initialize, discover the same permitted
      tools and read through one Teams session. B completes a read while A
      waits for an event and, separately, while A waits for approval.
- [x] Interrupt a stream, then close and reopen either session while the
      other keeps reading without signing in again. A's original proposal
      can be approved once, rejected or left to expire at its original
      deadline. Closing the last client leaves HTTP running.
- [x] Change grants with both clients connected. Both observe the new scope.
      A revoked write cannot dispatch. Neither client can edit grants or
      approve through MCP. Reconnecting never duplicates a write.
- [x] Bind only to `127.0.0.1`. Check Host and any Origin, enforce the
      24 MiB request limit and require one valid Bearer header on every
      `/mcp` request. Only static `GET /healthz` permits anonymous access.
- [x] Fresh installs and upgrades without a startup preference default to
      off. Existing settings survive the upgrade. **Start Server** and
      **Stop Server** persist across launches. **Quit** preserves the
      choice and removing the connection clears it. Test numbered releases
      and Nightly independently.
- [x] Delayed verification starts the server once only if still requested.
      Cancelling before verification prevents a late start. Losing verification
      blocks data until reverified without requiring an HTTP restart.
- [x] Occupy the chosen port with a temporary listener during manual and
      automatic startup. The failure and port remain visible on reopening
      the panel. Invalid ports are rejected. A successful retry on a new
      port preserves the token and prompts a URL update. An unexpected
      helper exit also requires manual recovery during this launch.
- [x] Corrupt settings block startup until explicit recovery. Verify reset
      and cancellation. Rotation invalidates old sessions while keeping the
      listener. Rotation, verification loss and shutdown expire unsent work.
- [x] The menu, executable, dependencies and scripts have no remaining MCP
      command transport or public demo. The migration guide works for both
      existing HTTP users and clients switching from a command.
- [x] Native Rust and Swift tests pass, including
      `cargo test --locked -p teams-mcp --lib browser_session::changes::`.
      Run `task test` and `task test TAG=nightly` on Apple Silicon.
- [x] Run `task package` and `task package TAG=nightly` for the
      [offline DMG checks](docs/decisions/0084-offline-transport-checks.md).
      The bundled helper rejects startup and token access before verification.
      Full MCP initialization and tool discovery run in the HTTP suite.
- [ ] Run the [required portable checks](CI-PLAN.md#co-potwierdza-required-ci)
      on Ubuntu for the submitted revision.

## Local verification

The working tree based on `e6df72d2` passed both native test suites and
both DMG checks on macOS 27.2.1 (Apple Silicon, app version 0.11.0).
Each variant passed 1,963 Rust tests. The default suite skips the separate
blank-browser isolation test. The Swift tests used disposable profiles
and synthetic Teams responses. The HTTP tests used real loopback connections.
The security, formatting and Clippy scripts also ran locally on macOS.

An optional read-only check in two real T3 Code threads follows the
[setup guide](README.md#t3-code) and [real-account rules](GUARDRAILS.md#testing-with-a-real-account).
Keep account data out of fixtures, logs and screenshots.
