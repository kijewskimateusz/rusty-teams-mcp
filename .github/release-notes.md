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

For stdio, configure the client to run
`/Applications/{app}/Contents/MacOS/teams-mcp` with argument `stdio`.
If updating a standalone CLI, change the client path too. Use the menu to
sign in with Chrome, Chromium, Edge or Brave. Access starts disabled.
Grant only the conversations you need (for example `48:notes`). Writes
require separate permission and owner approval by default.

## Verification and limitations

Native tests passed on Apple Silicon. The installed copy from this disk
image passed signature, architecture, CLI and offline MCP checks.
Server version {version}. Source commit `{sha}`.

Requires macOS 14 or later on Apple Silicon. The signature is ad hoc,
without Apple notarization. Offline checks use synthetic data. Tenant
policies apply. Scheduled delivery still needs live verification.

[Server guide]({repo}/blob/{sha}/crates/teams-mcp/README.md) · [Source]({repo}/commit/{sha})
