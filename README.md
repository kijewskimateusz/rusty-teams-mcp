# Teams MCP

Connect an AI assistant to your Microsoft Teams work or school account on a
**Mac with Apple Silicon**. Teams MCP runs a local Model Context Protocol (MCP)
server. You choose which conversations the assistant can read and which actions
it can take. By default, it has no access to conversations and cannot send messages.

[Download for macOS](https://github.com/kijewskimateusz/rusty-teams-mcp/releases) ·
[Installation](#install) · [T3 Code](#t3-code) ·
[Server guide](crates/teams-mcp/README.md)

> “Find the thread where we agreed on the release date. Summarize the replies
> and give me a link to the original post.”

When you ask this in your AI client, the assistant uses MCP tools to search
Teams and read the thread, then writes the summary. Use the menu bar app to
sign in, manage access and approve writes.

## What you can do

Your client discovers up to [51 tools](crates/teams-mcp/README.md#live-tools)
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

You need a local MCP client with Streamable HTTP support and a Mac with Apple Silicon. The menu bar app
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

### Nightly builds

**Teams MCP Nightly.app** can run alongside **Teams MCP.app**. Sign in
separately. Nightly starts without grants and keeps its own port, token
and startup choice across updates. Use separate client entries such as
`teams` and `teams-nightly`.

## Connect a client

If you already use HTTP, keep your URL and token. If your client launches
the old server command, disable that entry and close the sessions using it.
The command and its offline demo have been removed. Switch to a URL
connection in each client. Keep your Teams profile, grants and operation
history. The app leaves your client settings untouched.

### Streamable HTTP

1. Open Teams MCP. Wait for **Signed in** or choose **Sign In…**. Check
   the account and organization. Click **Start Server** and leave the
   menu app running.
2. Open **Client Setup**. Use **Copy URL** and **Copy Token** in your
   client's connection settings. The default URL is
   `http://127.0.0.1:40615/mcp` for numbered releases and
   `http://127.0.0.1:40616/mcp` for Nightly.
3. Choose Bearer authentication or set `Authorization: Bearer <token>`
   with the copied value. Keep the token out of URLs, prompts and logs.
   **Regenerate…** disconnects clients and replaces the token.

The server is off by default on a fresh install or an upgrade without a
saved startup choice. After a successful start, opening Teams MCP
starts the server again once Teams verifies your account. **Quit** keeps
that choice. **Stop Server** and **Cancel Start** turn it off while
preserving your sign-in. Manage opening the app at login in macOS.

Clients connected to the same installation share one Teams session,
permissions and review queue. One client can read while another waits
for a decision or event.
Closing a session leaves its proposals in **Write Approvals** until you
decide or the original deadline passes. See the [HTTP guide](crates/teams-mcp/README.md#streamable-http)
for port changes and troubleshooting.

<img src="macos/Tests/menu-demo.png" alt="Client Setup with the local HTTP URL, port and Bearer token controls" width="336">

### T3 Code

Configure one HTTP server in the T3 Code environment running on the same
Mac as Teams MCP. All threads using it share the permissions you grant.

1. If you previously configured a command, disable it and close the sessions
   running it. Leave your Teams connection in place.
2. Start [Streamable HTTP](#streamable-http) in Teams MCP. Keep the app open.
3. In T3 Code, open [Settings → Tools](https://t3.codes/docs/tools#mcp-servers).
   Add or edit the `teams` MCP server. Choose a URL connection and paste
   the address from **Copy URL**.
4. Add a header named `Authorization`. Mark its value as **Secret**.
   Type `Bearer`, one space, then paste the value from **Copy Token**.
   Save the server. Keep the token out of the URL, JSON examples and chats.
5. Start two new agent sessions in separate threads. Ask each to call
   `session_status`. Close one thread and repeat the check in the other.
   Reopen the first thread and check again. To test a read, follow the
   steps for [your own notes](#sign-in-and-read-your-own-notes).

After a port change, update the URL in T3 Code. After **Regenerate…**,
replace the secret header value. Start new agent sessions to use the changes.

## Sign in and read your own notes

1. Open **Teams MCP** from the menu bar. Choose your browser and **Sign In…**.
   Finish Microsoft sign-in for your work or school account. On later launches
   the app tries to reconnect to Teams even when the server stays stopped.
   If the connection fails, choose **Retry** under **Microsoft Teams**.
   After a timeout or service outage the app retries once when the network returns.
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
Choose **Add feedback** to [send a private comment](crates/teams-mcp/README.md#give-feedback-to-the-assistant)
with either decision. **Enter** in the field approves the original change,
including a deletion. Choose **Decline** to request a revision instead.
You can review the next row while your assistant checks the outcome.

<img src="macos/Tests/review-demo.png" alt="Write Approvals with a reply expanded between a group message and a channel post" width="336">

By default, every write needs your approval. In **Permissions → Review
exceptions**, select the actions that can proceed without asking. For
example, turn on **Add reactions** and leave **Remove reactions** off.
Each choice applies immediately to every client wherever you grant access.
Select **Require approval for all** to clear every exception.

<img src="macos/Tests/permissions-demo.png" alt="Review exceptions with automatic reaction additions and two inactive choices" width="336">

If **Skip individual approvals** was on, [upgrading](crates/teams-mcp/README.md#upgrading-permissions)
selects all 18 original groups. Check the list before reconnecting clients.
Integrations that read `sending_policy` or `skip_review` must switch to
[`write_policies`](crates/teams-mcp/README.md#can-i-send-a-message).

You can still ask your assistant to [require approval for one message](crates/teams-mcp/README.md#require-approval-for-one-message).
For example, “Reply ‘I agree’ to the Planning post, but send it only after
I approve.” The reply waits in **Write Approvals**. Other messages keep
following your usual settings.

### Privacy and sign-out

Activity, saved messages and event listeners can bring account-wide data
into the server before it filters results. Keep the browser profile private.
Anyone who can run commands as your macOS user can change permissions.

**Stop Server** disconnects clients and keeps Teams signed in. You can still
edit permissions. **Quit** also closes the browser and releases the profile.
Confirm **Remove connection** to clear
local browser data, settings, grants, the operation journal and HTTP token,
even offline. Remote content and your Teams account remain intact.

See [troubleshooting](crates/teams-mcp/README.md#session-and-troubleshooting)
for connection or delivery problems. If upgrading from named profiles,
[check which account carries over](crates/teams-mcp/README.md#upgrading-from-named-profiles)
before reconnecting. The previous `work` session and its permissions carry over.

## Build and test from source

Install the Xcode Command Line Tools and native Rust. The `host` line in
`rustc -vV` should read `aarch64-apple-darwin`. Start by cloning the repository.

```sh
git clone https://github.com/kijewskimateusz/rusty-teams-mcp.git
cd rusty-teams-mcp
```

To test and package the app from the repository root, install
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
