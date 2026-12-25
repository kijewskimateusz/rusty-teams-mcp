# Teams MCP

Connect an AI assistant to your Microsoft Teams work or school account on a
**Mac with Apple Silicon**. Teams MCP runs a local Model Context Protocol (MCP)
server. You choose which conversations the assistant can read and which actions
it can take. By default, it has no access to conversations and cannot send messages.

[Download for macOS](https://github.com/kijewskimateusz/rusty-teams-mcp/releases) ·
[Installation](#install) · [Offline demo](#try-the-offline-demo) ·
[Server guide](crates/teams-mcp/README.md)

> “Find the thread where we agreed on the release date. Summarize the replies
> and give me a link to the original post.”

When you ask this in your AI client, the assistant uses MCP tools to search
Teams and read the thread, then writes the summary. Use the menu bar app to
sign in, manage access and approve writes.

## What you can do

Your client discovers up to [50 tools](crates/teams-mcp/README.md#live-tools)
depending on the permissions you grant.

| Task | Available actions |
|---|---|
| Catch up | Read private, group and meeting chats, channel posts and replies. Check mentions and Activity, or wait for a change. |
| Find a conversation | Browse teams and channels. Search Teams, recently fetched messages or both. Open a message with surrounding context and get its Teams link. |
| Understand a message | Translate text, view image thumbnails and check available read receipts for your own chat messages. |
| Contact people | Search the directory, create a chat, send a message, post to a channel or reply with a quote. Include mentions and images. |
| Manage messages | React to messages or forward them. Edit, delete or restore your own messages where Teams allows it. |
| Organize conversations | Mark chats read or unread, save messages privately, manage shared pins, follow threads and adjust channel notifications. |
| Schedule delivery | Schedule a chat message, channel post or channel reply up to seven days ahead. List, edit or cancel pending drafts. |
| Transfer files | Upload or download [files up to 512 KiB](crates/teams-mcp/README.md#forward-messages-and-transfer-files) per call with separate permissions for each direction. |

Teams controls delivery of [scheduled messages](crates/teams-mcp/README.md#scheduled-messages-and-channel-notifications).
Closing the server or signing out leaves accepted drafts in Teams. Delivery
after shutdown still needs [live verification](crates/teams-mcp/README.md#teams-web-verification).

Teams Free, guest organizations, calls, media playback and calendar management
are [outside the scope of this project](ROADMAP.md#out-of-scope).

## Install

You need a local MCP client and a Mac with Apple Silicon. The menu bar app
requires **macOS 14 or later**. To sign in, install Chrome (default), Chromium,
Edge or Brave in `/Applications` or `~/Applications`. Only use Teams MCP where
your organization permits it.

### Menu bar app

1. Open [GitHub Releases](https://github.com/kijewskimateusz/rusty-teams-mcp/releases).
   Download the **DMG** under **Assets**. GitHub's source archives require a build.
2. In the download folder, run the checksum command in the release notes.
   Continue only if it reports `OK`.
3. Quit the old app and stop its MCP clients before updating. Open the DMG,
   drag **Teams MCP.app** into **Applications** and open the app. Look for
   the speech bubbles in the menu bar.

Older releases such as [0.11.0](https://github.com/kijewskimateusz/rusty-teams-mcp/releases/tag/v0.11.0)
use archives. For those versions, download the app ZIP and its matching
`.sha256` file, verify with `shasum -a 256 -c <checksum-file>` using the
actual filename, then extract the ZIP.

The app is signed ad hoc and lacks Apple notarization. If macOS displays a
warning, see [Apple's guidance on opening downloaded apps](https://support.apple.com/en-us/102445).

### Bundled server

Use the menu to sign in, manage access and approve writes. To run the bundled
stdio server from your current terminal, add it to your path and check its version.

```sh
export PATH="/Applications/Teams MCP.app/Contents/MacOS:$PATH"
teams-mcp --version
```

If you previously installed the standalone archive, update each MCP client's
command to use the executable inside the app. The offline guide and license
are inside `Contents/Resources`.

### Nightly builds

**Teams MCP Nightly.app** can run alongside **Teams MCP.app**. Open the
nightly app and sign in separately. It starts without grants and uses its
own HTTP token and port `40616`. Later nightlies update this same installation.
Use **Copy JSON** in each app to configure both `teams` and `teams-nightly`.

## Connect a client

Each installation uses one Teams account and one connection method at a
time. Use **stdio** for a client that can launch a local command. For clients
that need a URL, use [Streamable HTTP](#streamable-http) in 0.10.0 or later.

### Local stdio

Configure your client to run the bundled server with the single argument
`stdio`. If it accepts `mcpServers` JSON, use this configuration. For a
standalone installation, replace `command` with the absolute path from
`command -v teams-mcp`.

```json
{
  "mcpServers": {
    "teams": {
      "command": "/Applications/Teams MCP.app/Contents/MacOS/teams-mcp",
      "args": ["stdio"]
    }
  }
}
```

After signing in with the server stopped, choose **Start Server** in the
menu and connect one stdio client. **Client Setup** can copy the JSON or
executable path. With the menu closed, the client starts the server itself.
Disconnecting stops that server.

### Try the offline demo

Change `args` to `["stdio", "--demo"]` and reconnect. Ask your assistant to
search Teams for “budget”, or call `search_messages` with `{"query":"budget"}`.
Expect two matches, one in **Planning** and one in **Platform / General**.
The [six read-only demo tools](crates/teams-mcp/README.md#try-the-six-read-only-demo-tools)
use synthetic data without opening a browser or contacting Microsoft.
Restore `["stdio"]` and reconnect before signing in.

### Streamable HTTP

HTTP supports multiple clients on the same Mac. To change the transport or
port, choose **Stop Server** and then **Check Session**.

1. Choose **MCP Server → Client Setup → Streamable HTTP**, select a port and
   click **Start HTTP**. Keep the menu app running.
2. Use **Copy URL** and **Copy Token** in the client's connection settings.
   The default URL is `http://127.0.0.1:40615/mcp` for numbered releases and
   `http://127.0.0.1:40616/mcp` for nightly. Select Bearer authentication
   or set the header `Authorization: Bearer <token>` with the copied value.

All clients with the token share the same access. Keep it out of prompts and
logs. **Regenerate…** disconnects clients and replaces the token.
See the [HTTP guide](crates/teams-mcp/README.md#streamable-http) for connection details.

<img src="macos/Tests/menu-demo.png" alt="Client Setup with the local HTTP URL, port and Bearer token controls" width="336">

## Sign in and read your own notes

1. Open **Teams MCP** from the menu bar. Choose your browser and **Sign In…**.
   Finish Microsoft sign-in for your work or school account. A saved session
   can be verified with **Check Session**, even with the MCP server stopped.
2. Open **Permissions → Chats → Read → Selected**. Check your personal
   notes (`48:notes`). The change applies immediately to every connected client.
3. [Connect a client](#connect-a-client) and ask it to read your notes.
   Reading grants no sending access.

### Read the menu bar icon

Filled bubbles mean the server is running with a verified Teams session.
A dot means a request is waiting in **Write Approvals**. If the bubbles
are outlined, hover over the icon for the reason or open the
[menu](crates/teams-mcp/README.md#menu-bar) to check your Teams session.
A crescent identifies Nightly.

<img src="macos/Tests/menu-indicator-demo.png" alt="Standard and Nightly icons with outlined or filled bubbles and a dot for pending reviews, on light and dark backgrounds" width="624">

## Manage permissions

Use the macOS menu for every owner action. New profiles start with all
grants off. Choose **Off**, **Selected** or **All** independently for reading
and sending in chats and channels. **All** includes future conversations.
Opening **Selected** lets you browse privately. The first check replaces
**All** and removing the last check turns access off.

**Manage actions by conversation…** controls individual grants. To post a
file, grant read, send and file posting in the same conversation. Turning
off sending preserves the file grant. Removing read access clears both.
Activity, general alerts, saved messages, directory search and chat creation
have separate controls.

Open [**Write Approvals**](crates/teams-mcp/README.md#review-a-write) to
review pending changes from all clients. The oldest request opens first.
Select any row to inspect the action, destination and local deadline.
After you approve or decline, choose the next row while your assistant
checks the outcome.

<img src="macos/Tests/review-demo.png" alt="Write Approvals with a reply expanded between a group message and a channel post" width="336">

Confirm **Skip individual approvals** only if you intend every client to make all
current and future permitted changes without asking. This includes actions
such as creating chats. The switch grants no access. [Upgrading](crates/teams-mcp/README.md#upgrading-permissions)
keeps existing grants and restores individual approvals.

### Privacy and sign-out

Activity, saved messages and event listeners can bring account-wide data
into the server before it filters results. Keep the browser profile private.
Anyone who can run commands as your macOS user can change permissions.

**Stop Server** preserves your profile. Confirm **Remove connection** to clear
local browser data, settings, grants, the operation journal and HTTP token,
even offline. Remote content and your Teams account remain intact.

See [troubleshooting](crates/teams-mcp/README.md#session-and-troubleshooting)
for connection or delivery problems. If upgrading from named profiles,
[remove `--profile` and check your account](crates/teams-mcp/README.md#upgrading-from-named-profiles)
before reconnecting. The previous `work` session and its permissions carry over.

## Build and test from source

Install the Xcode Command Line Tools and native Rust. The `host` line in
`rustc -vV` should read `aarch64-apple-darwin`. Start by cloning the repository.

```sh
git clone https://github.com/kijewskimateusz/rusty-teams-mcp.git
cd rusty-teams-mcp
```

To install the stdio executable separately from the menu app, run

```sh
cargo install --locked --path crates/teams-mcp
teams-mcp --version
```

To test and package the app and CLI from the repository root, install
rustfmt, [Task](https://taskfile.dev/docs/installation) 3.48+ (`brew install go-task`),
Node.js 22 and Python 3.11.4+. The offline suite uses cached Cargo dependencies.
Packaging uses Swift and the macOS SDK from the Command Line Tools.

```sh
cargo fetch --locked --target aarch64-apple-darwin
task test
task package
```

The packager tests a copy of the app from the finished DMG, saves the
image in `dist/` and prints its SHA-256. To test and build a clean copy of
a committed revision in one command, run `task build REF=HEAD`. Add
`TAG=nightly` for the separate nightly installation. See [Taskfile.yml](Taskfile.yml)
for the commands behind each step.
The [optional Teams Web check](crates/teams-mcp/README.md#optional-teams-web-read-check)
requires an approved test account and runs separately.

## Releases

Pull requests and merges to `main` run [nine required checks](.github/workflows/test.yml)
on Ubuntu and a separate advisory dependency audit. [PR validation](CONTRIBUTING.md#when-a-pr-is-ready-for-review)
updates when the description changes. Maintainers [publish from a local Apple Silicon Mac](RELEASE-PLAN.md).
Each new release requires native tests and verification of the uploaded DMG.
See the [roadmap](ROADMAP.md) and [contributing guidelines](CONTRIBUTING.md).

Based on [Rusty Teams](https://github.com/danieldaeschle/rusty-teams).
Distributed under the [MIT license](LICENSE).
