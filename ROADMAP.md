# teams-mcp roadmap

The [standalone fork](MCP-PLAN.md) supports only
[macOS on Apple Silicon](docs/decisions/0056-apple-silicon-only.md).
It uses interactive Teams Web sign-in, stdio or local Streamable HTTP and on-demand
requests to Microsoft. The [server guide](crates/teams-mcp/README.md) describes
access limits and the behavior of each tool.

## First release

- Each installation uses [one Teams session](docs/decisions/0059-single-session.md)
  over one stdio connection or [local Streamable HTTP](docs/decisions/0061-streamable-http.md)
  with a configurable port and Bearer token. The owner manages access
  and reviews messages from the menu or CLI. Other writes and logout use
  the CLI. The offline demo is independent.
- The optional [macOS menu](crates/teams-mcp/README.md#menu-bar) shows local
  server and session status, starts the server, offers verification and sign-in, and
  stops the server on quit. It has no conversation view.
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

- **[Permissions](crates/teams-mcp/README.md#menu-permissions)** controls
  access to chats, channels, Activity and saved messages for all connected
  clients. All four settings start off.
- **Send messages** has three modes. **Off** is the default. **Require
  approval** queues each message, post or reply for up to ten minutes.
  **Send without review** allows immediate delivery. Both sending modes
  apply only to readable conversations. Changing the chat or channel
  selection resets sending unless the owner confirms the new scope.
- **[Message Approvals](docs/decisions/0063-menu-message-review.md)** shows
  a pending count when the panel opens or refreshes. The owner can inspect
  the recipient and outgoing message, expand long text, approve or decline
  the send, or leave it pending.
  The menu and CLI share the same one-use approvals and delivery checks.
  Other operations retain their own grants and terminal review.
- The owner can keep existing CLI selections. The backend applies only the
  edited categories, rejects stale changes and refreshes the available tools
  without restarting the server.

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

Each release packages the `aarch64-apple-darwin` executable, menu app, guide and license
in one `.tar.gz` archive with a separate `.sha256` file. The
[manual workflow](.github/workflows/build.yml) tests the selected commit and
previews release notes by default. A maintainer can prepare a verified draft,
review the notes and both files, then [publish on demand](RELEASE-PLAN.md).
A merge to `main` runs tests only.

## Later work

Stage 12 is on hold. Guest organizations and Teams Free remain outside the pilot.

Individual chat and channel selection stays available in the CLI. Possible
future menu work includes selecting conversations by Teams link, previewing
the full scope of a thread link, expiring read grants and separate permissions
per client.

## Out of scope

A desktop conversation UI, calls, media playback, calendar management and an
always-running sync service are outside this fork.
Meeting chats remain ordinary conversations. The original desktop product's
[roadmap](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73/ROADMAP.md)
describes the upstream project before the fork.
