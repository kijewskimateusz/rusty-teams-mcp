# teams-mcp

A local Microsoft Teams MCP server for work and school accounts. Connect a client over
stdio, sign in through Teams Web and fetch conversations when you need them. The MCP
client owns the process. Closing stdin also stops the temporary listener and browser.

The server can read chats and channel threads, open Activity notifications, search
messages, return Teams links, list shared pins, translate messages, check read
receipts for your own chat messages and wait for changes. The owner can also enable the private
saved list. Separate grants enable sending, quoting,
reacting, editing, soft deletion, recovery, read-state changes, saving, pinning
and thread following. [Scheduled messages and channel notifications](crates/teams-mcp/README.md#scheduled-messages-and-channel-notifications)
have separate controls. Teams holds accepted drafts after the server exits.
[Forwarding and file transfers](crates/teams-mcp/README.md#forward-messages-and-transfer-files)
have their own permissions per conversation. A new profile has no conversation access. The owner
reviews each write by default.

## Install

Extract the archive for your platform and put `teams-mcp` (`teams-mcp.exe` on
Windows) on your PATH. From a checkout with a current Rust toolchain and a native
C/C++ build toolchain, you can install the same program with Cargo.

```sh
cargo install --locked --path crates/teams-mcp
teams-mcp --version
```

On macOS and Linux, install Chrome, Chromium, Edge or Brave. Windows uses the
WebView2 runtime. Only sign in where your organization permits the integration.
Teams Web handles Microsoft sign-in and MFA in a separate profile. No separate
Entra app registration is required. Organizational access policies still apply.

## Connect a client

Replace the executable path with the installed absolute path. Use
`command -v teams-mcp` on Unix or `(Get-Command teams-mcp).Source` in PowerShell.

```json
{
  "mcpServers": {
    "teams": {
      "command": "/absolute/path/to/teams-mcp",
      "args": ["stdio", "--profile", "work"]
    }
  }
}
```

Start the client and call `session_status`. It should report `login_required`
on first use. To try the protocol without an account, change the arguments to
`["stdio", "--demo"]`. The demo offers six read-only tools with synthetic data.

## Sign in and read your own notes

In a terminal under the same OS user, grant access only to your personal notes.

```sh
teams-mcp login --profile work --allow-chat 48:notes
```

On macOS and Linux, the first login uses Chrome by default. To choose another
browser, add `--browser chromium`, `--browser edge` or `--browser brave` to that
command. The profile remembers your choice. Windows uses WebView2.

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
user can change the grants. Give separate clients different profile names.
To remove this profile, including its local session and operation journal, run

```sh
teams-mcp logout --profile work --confirm
```

## Build and test from source

The [Cargo workspace](Cargo.toml) builds only `teams-mcp`. The offline suite uses
cached dependencies, Bash and Node.js. Release packaging also needs Python 3.11+.

```sh
cargo fetch --locked
./scripts/test-teams-mcp.sh
cargo build --locked --release
python3 scripts/package-teams-mcp.py
```

Packaging produces a native archive and a SHA-256 checksum under `dist/`. The
script starts the extracted binary in demo mode and with an empty profile,
checks MCP discovery and verifies clean shutdown without a login. See the
[Windows instructions](docs/build-windows.md), [roadmap](ROADMAP.md) and
[implementation plan](MCP-PLAN.md) for platform checks and current limitations.
The [optional read check](crates/teams-mcp/README.md#optional-teams-web-read-check)
measures remote search and diagnoses listener gaps on an approved test account.
It runs separately from the offline suite.

## Releases

A merge into `main` runs tests. The [current packaging workflow](.github/workflows/build.yml)
publishes a GitHub Release when a `v*` tag is pushed. A manual run builds artifacts
for inspection. The [release plan](RELEASE-PLAN.md) proposes a manually prepared
draft with release notes, three archives and their SHA-256 checksums.

Based on [Rusty Teams](https://github.com/danieldaeschle/rusty-teams).
Distributed under the [MIT license](LICENSE).
