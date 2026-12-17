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
Teams and read the thread, then writes the summary. The optional menu bar app
lets you sign in and check the connection.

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

Open [GitHub Releases](https://github.com/kijewskimateusz/rusty-teams-mcp/releases)
and expand **Assets** for the version you want. Choose **one** package and its
matching `.sha256` file. GitHub's **Source code** archives require a build.

- **0.9.0 pilot** uses stdio and terminal commands for permissions and approvals.
- **0.10.0** adds [Streamable HTTP](#streamable-http) and
  [menu controls](#manage-permissions) for permissions and approvals.
- **0.11.0** lets you select individual chats and channels in the menu.

The examples below use 0.11.0. You can also [build from source](#build-and-test-from-source).

### Menu bar app

1. Download `Teams-MCP-<version>-macOS-arm64.zip` and its checksum. For the
   [0.11.0 release](https://github.com/kijewskimateusz/rusty-teams-mcp/releases/tag/v0.11.0),
   use the [app ZIP](https://github.com/kijewskimateusz/rusty-teams-mcp/releases/download/v0.11.0/Teams-MCP-0.11.0-macOS-arm64.zip)
   and [SHA-256 file](https://github.com/kijewskimateusz/rusty-teams-mcp/releases/download/v0.11.0/Teams-MCP-0.11.0-macOS-arm64.zip.sha256).
2. In Terminal, run the check in the folder containing both files. Replace
   `0.11.0` with the version you downloaded.

   ```sh
   shasum -a 256 -c Teams-MCP-0.11.0-macOS-arm64.zip.sha256
   ```

3. If the check reports `OK`, open the ZIP in Finder, drag **Teams MCP.app**
   into **Applications** and open it. Look for two speech bubbles in the menu
   bar. The app includes the server.

The app is signed ad hoc and lacks Apple notarization. If macOS displays a
warning, see [Apple's guidance on opening downloaded apps](https://support.apple.com/en-us/102445).

### Standalone command line

Download `teams-mcp-<version>-aarch64-apple-darwin.tar.gz` and its checksum.
This archive also includes the app, guide and license. Run these commands in
the download folder with the version you chose.

```sh
version=0.11.0
name="teams-mcp-$version-aarch64-apple-darwin"
shasum -a 256 -c "$name.tar.gz.sha256" &&
  tar -xzf "$name.tar.gz" &&
  "./$name/teams-mcp" --version
```

Move the extracted `teams-mcp` executable to a directory on your `PATH`.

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

The client starts the server automatically. Only one live stdio client can
connect at a time. Disconnecting it stops the server. In 0.10.0 or later, you
can also use **MCP Server → Client Setup → stdio → Copy JSON** or **Copy Path**.
Once connected, [try the demo](#try-the-offline-demo) or
[sign in to Teams](#sign-in-and-read-your-own-notes).

### Try the offline demo

Change `args` to `["stdio", "--demo"]` and reconnect. Ask your assistant to
search Teams for “budget”, or call `search_messages` with `{"query":"budget"}`.
Expect two matches, one in **Planning** and one in **Platform / General**.
The [six read-only demo tools](crates/teams-mcp/README.md#try-the-six-read-only-demo-tools)
use synthetic data without opening a browser or contacting Microsoft.
Restore `["stdio"]` and reconnect before signing in.

### Streamable HTTP

HTTP supports multiple clients on the same Mac. Choose **Stop Server** before
switching connection methods or changing the port.

1. Choose **MCP Server → Client Setup → Streamable HTTP**, select a port and
   click **Start HTTP**. Keep the menu app running.
2. Use **Copy URL** and **Copy Token** in the client's connection settings.
   The default URL is `http://127.0.0.1:40615/mcp`. Select Bearer authentication
   or set the header `Authorization: Bearer <token>` with the copied value.

All clients with the token share the same access. Keep it out of prompts and
logs. **Regenerate…** disconnects clients and replaces the token.
See the [HTTP guide](crates/teams-mcp/README.md#streamable-http) for CLI setup.

<img src="macos/Tests/menu-demo.png" alt="Client Setup with the local HTTP URL, port and Bearer token controls" width="336">

## Sign in and read your own notes

Call `session_status` in your connected client. This local check reports
`login_required` on first use. You can choose **Sign In…** in the menu bar
and then [set permissions](#manage-permissions). Signing in alone grants no
conversation access on a new installation.

To try a first read with access limited to your own notes, follow these steps
on a fresh installation. If you already have access, `--allow-chat` replaces
your existing chat selection.

1. In Terminal, run the command below as the same macOS user. To use a
   browser other than Chrome, append `--browser chromium`, `--browser edge`
   or `--browser brave` on first login.

   ```sh
   "/Applications/Teams MCP.app/Contents/MacOS/teams-mcp" login --allow-chat 48:notes
   ```

   For a standalone install, use `teams-mcp login --allow-chat 48:notes`.
2. Complete Microsoft sign-in and MFA in the browser. Keep the window open
   until the command succeeds.
3. Refresh the client's tool list and call `read_messages` with
   `{"conversation_id":"48:notes","limit":5}`. Reading messages leaves their
   read state unchanged.

Teams MCP uses a separate Teams Web browser profile. No separate Entra app
registration is required. The server fetches messages on demand and keeps its
message cache in memory. The browser can retain session data and the MCP
client can retain results. Enter Microsoft credentials only in the browser.

## Manage permissions

Use `teams-mcp access` to [select chats and channels](crates/teams-mcp/README.md#change-access-or-log-out)
and `teams-mcp policy` to [allow specific actions](crates/teams-mcp/README.md#choose-permissions).
Each write requires approval by default. Run `teams-mcp review` in your own
terminal to [approve or reject a request](crates/teams-mcp/README.md#review-a-write).
MCP tools cannot grant access or approve requests. For app-only installs,
replace `teams-mcp` in these commands with the quoted path in the login example.

### Menu controls in 0.10.0 and later

After signing in, open **Permissions** in the menu bar. Set access to chats,
channels, Activity and saved messages for all connected clients. New accounts
start with everything off. **Selected** includes conversations you chose in
the CLI.

In **0.11.0 or later**, start the server and choose **Selected** or **Edit**
to search by name or paste a Teams link. Check the chats or channels you want
to share, choose **Done**, then **Save Changes**. A message link identifies
the whole chat or channel. [Read about scope and CLI rules](crates/teams-mcp/README.md#menu-permissions).

Under **Send messages**, choose how clients can send messages, posts and
replies in readable conversations.

- **Off** blocks sending and is the default.
- **Require approval** queues each message for up to ten minutes. Click
  **Save Changes**, then open **Message Approvals** while the server is active.
  Check the recipient and text, then choose **Approve** or **Decline**.
  Closing the panel leaves the request pending.
- **Send without review** lets all connected clients send immediately after
  you confirm **Enable Direct Sending**.

Changing chat or channel access resets the sending mode unless you choose
a mode for the new selection when saving. Other actions, such as editing,
forwarding and uploading, keep their own permissions and terminal review.

<img src="macos/Tests/permissions-demo.png" alt="Menu permissions with Require approval selected" width="336">
<img src="macos/Tests/picker-demo.png" alt="Selecting individual chats in the macOS menu" width="336">
<img src="macos/Tests/review-demo.png" alt="Reviewing a group message before approving or declining it" width="336">

### Privacy and sign-out

Activity, saved messages and event listeners can bring account-wide data
into the server before it filters results. Keep the browser profile private.
Anyone who can run commands as your macOS user can change permissions.

Stopping the server preserves your local session and permissions. To remove
them and the operation journal, run `teams-mcp logout --confirm`.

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

For a CLI-only installation, run

```sh
cargo install --locked --path crates/teams-mcp
teams-mcp --version
```

To test and package the app and CLI from the repository root, install
rustfmt, Bash, Node.js and Python 3.11+. The offline suite uses cached Cargo
dependencies. Packaging uses Swift and the macOS SDK from the Command Line Tools.

```sh
cargo fetch --locked --target aarch64-apple-darwin
./scripts/test-teams-mcp.sh
cargo build --locked --release -p teams-mcp
python3 scripts/package-teams-mcp.py
```

The packager verifies the app and server and writes a `.tar.gz` and its SHA-256
checksum to `dist/`. Open the archive in Finder and move **Teams MCP.app** to
**Applications**, then [connect your client](#connect-a-client).
The [optional Teams Web check](crates/teams-mcp/README.md#optional-teams-web-read-check)
requires an approved test account and runs separately.

## Releases

Merges to `main` run [tests](.github/workflows/test.yml). Maintainers use
[Prepare release](.github/workflows/build.yml) to preview or draft a release
and publish it manually on GitHub. See the [release guide](RELEASE-PLAN.md),
[roadmap](ROADMAP.md) and [contributing guidelines](CONTRIBUTING.md).

Based on [Rusty Teams](https://github.com/danieldaeschle/rusty-teams).
Distributed under the [MIT license](LICENSE).
