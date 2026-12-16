# teams-mcp {version}

Run Microsoft Teams on demand over stdio on a Mac with Apple Silicon. Use
Google Chrome (default), Chromium, Edge or Brave for interactive Teams Web sign-in.

{changes}

## Install or update

Download both files from Assets and verify them in the same directory.

```sh
shasum -a 256 -c {archive}.sha256 &&
  tar -xzf {archive} &&
  ./{folder}/teams-mcp --version
```

For a new installation, put the executable on your PATH and configure your MCP
client to run it with `stdio`. To authorize only your own notes,
run `teams-mcp login --allow-chat 48:notes` in a terminal.
Complete sign-in and MFA in the browser. Conversation access starts
disabled. Writes require separate grants and owner review by default.

On macOS 14 or later, optionally move `Teams MCP.app` to Applications and open it.
Use the menu bar icon to check server status, verify your Teams session or
sign in. Quitting the menu stops the server without logging out.

To update, stop the client connection, quit the menu and back up your installation.
Replace the whole app and any separately installed executable with the new
versions. The server now uses one session and allows one live connection at
a time. If you used named profiles, it retains only the previous `work` session
and grants. Other accounts' files stay untouched. Before reconnecting, check
that this is the intended account and remove `--profile` and its value from
your client and scripts. Check `session_status`. Logging out removes the
current session, grants and operation journal.

## Verification and limitations

Offline tests include MCP discovery with demo data and an empty session.
Release checks do not sign in to a Teams account. Tenant policies apply.
Scheduled delivery still needs verification in a single-member test channel.
The checksum verifies file integrity. This build has no Apple notarization.

[Server guide]({repo}/blob/{sha}/crates/teams-mcp/README.md) · [Source]({repo}/commit/{sha})
