# teams-mcp

A local Microsoft Teams MCP server for work and school accounts. It requires
**macOS on Apple Silicon**. Connect a client over stdio, sign in through Teams Web
and fetch conversations when you need them. The MCP client owns the process.
Closing stdin also stops the temporary listener and browser.

The server can read chats and channel threads, open Activity notifications, search
messages, return Teams links, list shared pins, translate messages, check read
receipts for your own chat messages and wait for changes. The owner can also enable the private
saved list. Separate grants enable sending, quoting,
reacting, editing, soft deletion, recovery, read-state changes, saving, pinning
and thread following. [Scheduled messages and channel notifications](crates/teams-mcp/README.md#scheduled-messages-and-channel-notifications)
have separate controls. Teams holds accepted drafts after the server exits.
[Forwarding and file transfers](crates/teams-mcp/README.md#forward-messages-and-transfer-files)
have their own permissions per conversation. Conversation access starts disabled.
The owner reviews each write by default.

## Install

Download `teams-mcp-<version>-aarch64-apple-darwin.tar.gz` and its `.sha256`
file into the same directory. Verify the checksum from that directory.

```sh
shasum -a 256 -c teams-mcp-*-aarch64-apple-darwin.tar.gz.sha256
```

If the check passes, extract the archive and put `teams-mcp` on your PATH.

Optionally move **Teams MCP.app** to Applications and open it on macOS 14 or
later. Click the two speech bubbles in the menu bar to [check the server and
Teams session](crates/teams-mcp/README.md#menu-bar). The app includes the same
server at `/Applications/Teams MCP.app/Contents/MacOS/teams-mcp`. You can use
that path in your MCP client. The build is ad hoc signed and has no Apple
notarization.

<img src="macos/Tests/menu-demo.png" alt="Teams MCP menu showing an active server, a verified session and the quit button with synthetic data" width="336">

To install just the CLI from a checkout, use the Xcode Command Line Tools and a native Rust
toolchain. The `host` line in `rustc -vV` should say `aarch64-apple-darwin`.

```sh
cargo install --locked --path crates/teams-mcp
teams-mcp --version
```

For Teams Web, install Chrome, Chromium, Edge or Brave in `/Applications` or
`~/Applications`. Only sign in where your organization permits the integration.
Teams Web handles Microsoft sign-in and MFA in an isolated browser profile. No separate
Entra app registration is required. Organizational access policies still apply.

## Connect a client

Replace the executable path with the absolute path from `command -v teams-mcp`.

```json
{
  "mcpServers": {
    "teams": {
      "command": "/absolute/path/to/teams-mcp",
      "args": ["stdio"]
    }
  }
}
```

Each installation uses one Teams account and one live stdio connection.
Disconnect the current client before connecting another. Separate Macs can
use the same configuration. Each signs in and stores its own permissions.

**Upgrading from named profiles** — Stop the old server and remove `--profile`
and its value from your client and scripts. The server keeps the previous
`work` session and its grants. It ignores other accounts and leaves their
files untouched. [Check which account you intend to use before reconnecting](crates/teams-mcp/README.md#upgrading-from-named-profiles).

Start the client and call `session_status`. It should report `login_required`
on first use. To try the protocol without an account, change the arguments to
`["stdio", "--demo"]`. The demo offers six read-only tools with synthetic data.

## Sign in and read your own notes

In a terminal under the same OS user, grant access only to your personal notes.

```sh
teams-mcp login --allow-chat 48:notes
```

The first login uses Chrome by default. To choose another browser, add
`--browser chromium`, `--browser edge` or `--browser brave` to that command.
The server remembers your choice.

Complete sign-in in the Microsoft window. Leave it open until the command
succeeds. Refresh the client's tool list and call `read_messages` with
`{"conversation_id":"48:notes","limit":5}`. Ordinary reads leave read state alone.
Subsequent sessions attempt silent sign-in on the first permitted online request.

The [server guide](crates/teams-mcp/README.md) covers tool arguments, chat and channel
access, Activity, approvals, retries and troubleshooting. Enabling Activity,
the saved list or a listener can bring account-wide data into the process
before scope filtering. Use `--allow-saved` only if you want to share saved
items from the permitted conversations. Shared pins affect other participants.
If `wait_for_event` reports `resync_required`, refresh the indicated data even when
an event arrived. Remote search can take longer than local search.

Keep the browser profile private. Anyone able to run owner commands as your OS
user can change the grants. To remove the local session, its permissions
and the operation journal, run

```sh
teams-mcp logout --confirm
```

## Build and test from source

The eight crates in the [Cargo workspace](Cargo.toml) build one executable,
`teams-mcp`. Use the native Rust toolchain above with rustfmt. The offline suite
uses cached dependencies, Bash, Node.js and Python 3.11+. The menu tests and
packager use the Swift compiler and macOS SDK from the Xcode Command Line Tools.

```sh
cargo fetch --locked --target aarch64-apple-darwin
./scripts/test-teams-mcp.sh
cargo build --locked --release
python3 scripts/package-teams-mcp.py
```

Packaging produces a `.tar.gz` archive and a SHA-256 checksum under `dist/`.
The script requires a Mach-O executable containing only the `arm64` architecture
and checks the executable, the Swift menu app and their linked libraries.
It verifies the extracted bundle signature and local session status,
then starts the extracted binary in demo mode
and with an empty session, checks MCP discovery and verifies clean shutdown
without a login. See the [roadmap](ROADMAP.md) and [implementation plan](MCP-PLAN.md)
for current limitations.

The [optional read check](crates/teams-mcp/README.md#optional-teams-web-read-check)
measures remote search and diagnoses listener gaps on an approved test account.
It runs separately from the offline suite.

## Releases

Merges run [tests](.github/workflows/test.yml). To prepare a release, select
[Prepare release](.github/workflows/build.yml) in Actions on protected `main`
and enter the Cargo version without a `v` prefix. Leave `dry_run` checked
to preview the notes and download the tested archive and checksum from Actions.

Run it again with `dry_run` unchecked to create a draft at that run's commit.
Check the revision, notes and both assets. After the summary says
`Ready for manual review`, choose **Publish release** in GitHub Releases
when you want to ship. Pushing a tag does not trigger a release.
The [release guide](RELEASE-PLAN.md) covers retries and rollback.

Based on [Rusty Teams](https://github.com/danieldaeschle/rusty-teams).
Distributed under the [MIT license](LICENSE).
