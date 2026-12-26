# Teams MCP {tag}

{changes}

[All changes since {start}]({repo}/compare/{base}...{sha})

## Install or update

Download **{image}**. In the download folder, verify its SHA-256 in Terminal.

```sh
printf '%s\n' '{digest}  {image}' | shasum -a 256 -c -
```

Continue only if the result is `OK`. Quit the previous app and stop its
MCP clients before replacing it. Open the disk image, drag **{app}** to
Applications and start the app. {profile}

Use the menu to sign in or verify Teams. Before reconnecting clients,
check **Permissions → Review exceptions**.

- A new profile starts with access disabled. Grant only the conversations
  you need (for example `48:notes`). Writes require separate permission
  and owner approval by default.
- Upgrading preserves your grants. If **Skip individual approvals** was on,
  all 18 original groups are selected, including groups without access.
  If it was off or your profile predates that switch, every write needs
  approval. New groups start with review. New actions in a selected group
  inherit its exception wherever you grant access.
- Integrations that read `sending_policy` or `session_status.skip_review`
  must switch to [`write_policies`]({repo}/blob/{sha}/crates/teams-mcp/README.md#can-i-send-a-message).

Choose **Start Server** if stopped and keep the app running.
Existing HTTP users keep their URL and token.
If your client launched a command, disable that entry and switch to
[Streamable HTTP]({repo}/blob/{sha}/README.md#streamable-http) with the
URL and Bearer token from **Client Setup**. The app remembers a successful
start until you stop the server or cancel startup.

Once this version saves HTTP settings, older versions may reject them.
See the [upgrade guide]({repo}/blob/{sha}/RELEASE-PLAN.md#aktualizacja-i-powrót-do-poprzedniej-wersji).

## Verification and limitations

Native tests passed on Apple Silicon. The installed copy from this disk
image passed signature, architecture, version and private helper checks.
The helper refused to start HTTP or reveal a token before verification.
Separate HTTP tests covered MCP initialization and tool discovery.
Server version {version}. Source commit `{sha}`.

Requires macOS 14 or later on Apple Silicon. The signature is ad hoc,
without Apple notarization. Offline checks use synthetic data. Tenant
policies apply. Scheduled delivery still needs live verification.

[Server guide]({repo}/blob/{sha}/crates/teams-mcp/README.md) · [Source]({repo}/commit/{sha})
