# Keep me signed in to Teams when I stop the MCP server

Local plan for [#22](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/22).
Review of [PR #35](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/35)
changed two requirements. The panel omits the historical verification date.
Connection errors expire when the helper exits.
See [ADR 0085](docs/decisions/0085-menu-teams-session.md) for the session
lifecycle, [ADR 0086](docs/decisions/0086-menu-silent-resume.md) for
automatic recovery and [ADR 0076](docs/decisions/0076-menu-bar-readiness.md)
for the menu bar icon.

## User need

I stop the MCP server to disconnect my assistants. When I reopen the
menu, I want to see that Teams is still signed in and the server is
stopped. When I relaunch the app, I want it to try my saved sign-in and
tell me whether I need to do anything.

## What the owner sees

Always show **Microsoft Teams** and **MCP Server** as separate cards.
Replace **Last verified** and **Check Session** with the current sign-in
status and the action available now.

<img src="macos/Tests/session-demo.png" alt="Microsoft Teams signed in while the MCP server is stopped. Permissions remain available." width="336">

| Microsoft Teams | When | Action or detail |
|---|---|---|
| Signed in | Teams MCP verified the account and home organization in this session. | For limited availability, add “Some Teams features are unavailable.” |
| Connecting… | A sign-in or verification attempt is in progress. | During interactive sign-in, ask the owner to finish in the browser. |
| Sign-in saved | The saved profile still needs verification, for example after the helper exits. | **Retry** reconnects without opening the sign-in window. |
| Sign-in required | First sign-in or Microsoft requires interaction, including MFA. | **Sign In…** opens the sign-in window. |
| Couldn't connect | The app could not confirm the saved sign-in, for example after a timeout or service outage. | “We couldn't connect to Microsoft Teams. Try again later.” **Retry** attempts a silent resume. |
| Couldn't connect | The selected browser cannot open or its profile is busy. | Explain which local problem to fix before choosing **Retry**. |

Keep the existing safeguards for exceptional cases. A confirmed account or
organization mismatch revokes grants and requires **Remove connection…**.
If the menu cannot read local status, show **Local status unavailable**,
lock actions that require verification and clear stale readiness. In both
cases, suppress **Retry** and **Sign In…**.

## Launch and recovery

- On app launch, reuse a verified session. For an unchecked saved sign-in,
  try once in the installation's isolated browser profile, even if the
  panel stays closed. Open a visible window only on **Sign In…**.
- After a connection failure, try again on **Retry**, the next authorized
  MCP request that needs Teams or the next app launch. When the network
  returns, retry once after a timeout or service outage. Wait for any
  verification by the menu or a client to finish. Skip the retry if it
  succeeds or the Mac goes offline again. Closing the MFA window leaves
  the current session waiting for **Sign In…**.
- If Microsoft recovers while the Mac stays online, the failure may remain
  visible until the next attempt. No timer contacts Microsoft to check.
  Opening the panel, **Refresh**, wake and menu bar polling read local
  status only. Keep MCP discovery and `session_status` local too.

## Server and account controls

- While **Stopped**, enable **Start Server** only for a verified owner.
  Resume Teams even when [server startup](docs/decisions/0083-server-startup.md)
  is off. Start HTTP after verification only if a start is still pending.
- **Running** means the local HTTP server is listening. Loss of verification
  blocks access to Teams data and locks settings while HTTP stays up.
  After successful verification, clients can work again without restarting
  the server. **Stop Server** remains available during sign-in and verification.
- **Stop Server** disconnects clients and ends waits. Expire unsent work
  and preserve recorded delivery outcomes. Keep the verified browser,
  permissions and HTTP configuration available to the owner. Restarting
  the server cannot restore old client sessions or replay writes. Honor an
  identity check already in progress only for the same Teams session.
  Discard the client's data and park the idle tab.
- **Quit** also closes the browser and releases the profile. Only confirmed
  **Remove connection…** clears the local connection and its data.

## Scope and compatibility

[Issue #19](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/19)
established [HTTP as the only client transport](docs/decisions/0082-http-only.md).
Clients can disconnect independently. The server stays up even after the
last client leaves. The menu retains the profile even after a failed resume.
Quitting releases it for the next launch.
This change covers one installation and one Teams account. Multiple profiles
and a separate **Sign Out** action are outside scope.

Keep the [MCP session states and errors](crates/teams-mcp/README.md#session-states-and-tool-errors),
including `last_verified_at`. A historical timestamp cannot unlock settings.
No new verification history is needed. Keep the permission, approval,
identity and browser isolation checks in Rust.

## Acceptance criteria and synthetic tests

The [menu tests](macos/Tests/MenuTests.swift) simulate network events and
exercise the private helper. The [transport tests](crates/teams-mcp/src/browser_session/menu.rs)
use local HTTP clients with synthetic Teams responses. The
[session loss tests](crates/teams-mcp/src/browser_session/changes/session_loss.rs)
check authorization and delivery after recovery. The [process tests](crates/teams-mcp/tests/browser_session.rs)
check profile locks, removal and shutdown.

Run `task test` and `task test TAG=nightly` on Apple Silicon.

- [x] Launch with no account. Show **Sign-in required** and **Stopped**. No browser opens until the owner chooses **Sign In…**.
- [x] Launch with a saved account and leave the panel closed. Open it during a delayed resume. **Connecting…** changes to **Signed in** with the server **Stopped**. Reopen, refresh, wake and advance the local polling timer. The verification count stays at one.
- [x] Start HTTP, connect two clients and leave a proposal pending. Stop the server. Both clients disconnect, the proposal expires and the approval dot clears. The owner can still edit permissions. Start again without another interactive sign-in.
- [x] Simulate a timeout or HTTP 503 during verification. Show **Couldn't connect** and **Retry** even after reopening the panel. Keep the profile and grants. Restore the network once and deliver duplicate notifications. Only one new attempt runs.
- [x] Restore the service without changing the network. Idle polling makes no online attempts. Test **Retry** and an authorized online request separately. Both recover without replaying a write. A denied request makes no attempt.
- [x] Return a 503 for message history after successful verification. Keep **Signed in**, show the feature warning and preserve pending reviews. A successful online request clears the warning.
- [x] Require MFA while HTTP is running. Show **Sign-in required** and **Running**. Block data access until the owner signs in. Recovery keeps HTTP running and cannot revive expired approvals.
- [x] Quit and relaunch with a saved sign-in. The old browser and profile lock are released. On launch the app tries once to resume. HTTP starts only with the saved startup choice enabled and successful verification.
- [x] Check an account mismatch across restart, an unreadable local status and confirmed removal. No stale result unlocks controls or reconnects a removed account.
- [x] Verify the panel, tooltip and VoiceOver never direct the owner to **Check Session**. The icon shows readiness only with a running server and a verified session. Check isolation between numbered and Nightly installations.
