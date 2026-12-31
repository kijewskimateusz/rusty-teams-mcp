# teams-mcp roadmap

The [standalone fork](MCP-PLAN.md) supports only
[macOS on Apple Silicon](docs/decisions/0067-portable-ci.md).
It uses interactive Teams Web sign-in, local Streamable HTTP and on-demand
requests to Microsoft. The [server guide](crates/teams-mcp/README.md) describes
access limits and the behavior of each tool.

## First release

- Each installation uses [one Teams session](docs/decisions/0059-single-session.md)
  over [local Streamable HTTP](docs/decisions/0082-http-only.md)
  with a configurable port and Bearer token. [Multiple clients](ISSUE-19.md)
  can read while another client waits for an approval or event.
- The [macOS menu](crates/teams-mcp/README.md#menu-bar) handles sign-in,
  verification, client setup, permissions, approvals and local removal.
  The app [remembers whether to start the server](docs/decisions/0083-server-startup.md)
  after verification. It [resumes the saved sign-in](docs/decisions/0086-menu-silent-resume.md)
  even with automatic startup off and [keeps Teams open](docs/decisions/0085-menu-teams-session.md)
  when the owner stops the server.
- The [menu bar icon](docs/decisions/0076-menu-bar-readiness.md) shows
  filled bubbles when the server is running with a verified Teams session.
  A dot flags [pending reviews](MCP-PLAN.md#gotowość-i-zatwierdzenia-na-pasku-menu)
  even when the owner needs to reconnect or sign in again. A crescent
  identifies Nightly.
- Chats, channel threads, Activity, message links and local, server and hybrid
  search are available. A client can request a temporary event listener.
- Writes have separate grants, version checks where applicable, a review
  queue and a bounded journal. Account and organization checks guard reads
  and writes.
- Stage 8 adds per-wait gap reasons and optional search timings. The server
  bounds each remote page and shares directory checks across hits. The
  [read-only check](scripts/check-teams-mcp-reads.py) reproduced a service
  loss report during registration and verified search paging on macOS.
- Verify additional writes only on permitted test destinations.

### Manage permissions from the macOS menu

- Verify the account and home organization before editing settings. Recovery
  and confirmed local removal remain available with the transport stopped.
- [Permissions](crates/teams-mcp/README.md#menu-permissions) apply immediately
  across clients. Chat and channel read and send scopes, Activity, saved
  messages and individual actions start off. Publishing requires overlapping
  read, send and any additional action grants.
- [Write Approvals](crates/teams-mcp/README.md#review-a-write) supports every
  action. The verified owner can select [review exceptions](ISSUE-36.md)
  in **Permissions**, such as adding reactions while still reviewing removals.
  Clients can check the [policy for each action](crates/teams-mcp/README.md#can-i-send-a-message).
  [Upgrading](crates/teams-mcp/README.md#upgrading-permissions) preserves
  grants and converts an enabled global exception to the 18 original groups.
- Users can [require approval for one message](crates/teams-mcp/README.md#require-approval-for-one-message)
  without changing the default for other messages or clients.
- An owner can [give the assistant feedback](crates/teams-mcp/README.md#give-feedback-to-the-assistant)
  when approving or declining a write. The latest receipt is visible for
  five minutes. A requested revision returns for approval.
- Revocation ends dependent work before dispatch. Unrelated requests retain
  their deadlines. Expanding access applies to new requests.

## Stage 9

- [Saved messages, pins and thread following](crates/teams-mcp/README.md#saved-messages-pins-and-thread-following)
  are available. Private saved-list access is opt-in. The owner grants
  `save`, `pin` and `follow` separately for each conversation.
- Chrome on macOS verified the three reads and saving and removing a new
  personal note. Shared pin changes and follow changes have synthetic coverage.
  A live check of those writes needs an authorized destination and scope.

## Stage 10

- Check [read receipts and translation](crates/teams-mcp/README.md#read-receipts-and-translation)
  on demand. A receipt lookup leaves the conversation's read state unchanged.
- [Forward messages and transfer files](crates/teams-mcp/README.md#forward-messages-and-transfer-files)
  with separate conversation grants. A forward checks both ends. File
  transfers are limited to 512 KiB per call and use verified references.

## Stage 11

- [Manage scheduled messages](crates/teams-mcp/README.md#scheduled-messages-and-channel-notifications)
  in a permitted chat, channel or channel thread. Teams stores each accepted
  draft. The local process can exit after the request.
- Read personal channel notifications and set the level and reply preference
  with a separate grant. Changes leave individual thread follows intact.
- The live delivery check is pending a verified single-member channel.
  The synthetic restart test covers duplicate prevention across a delivery.

## Distribution

[Portable checks](CI-PLAN.md) run on Ubuntu. The supported platform remains
macOS on Apple Silicon. A maintainer [tests and publishes](RELEASE-PLAN.md)
from a local Mac. Each release includes one verified DMG with the menu
app, bundled server, guide and license. Its SHA-256 is in the release notes.

[On-demand nightlies](docs/decisions/0070-nightly-installation.md) run
alongside numbered releases with their own sign-in and permissions.

## Later work

Stage 12 is on hold. Guest organizations and Teams Free remain outside the pilot.

Possible future menu work includes expiring read grants and separate
permissions per client.

## Out of scope

A desktop conversation UI, calls, media playback, calendar management and an
always-running sync service are outside this fork.
Meeting chats remain ordinary conversations. The original desktop product's
[roadmap](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73/ROADMAP.md)
describes the upstream project before the fork.
