# Build teams-mcp on Windows

Use native PowerShell with a current Rust MSVC toolchain, Visual Studio C++ Build
Tools, the Windows SDK and the WebView2 runtime for sign-in. From the repository
root, build and test the server before connecting an account.

```powershell
cargo build --locked --release -p teams-mcp
cargo test --locked --workspace
node --test crates/chatsvc/tests/trouter_observer.mjs
.\target\release\teams-mcp.exe --version
python scripts/package-teams-mcp.py
```

The Python 3.11+ packaging script checks the extracted executable in an
isolated directory and creates a ZIP plus checksum under `dist`. Set the
client command to the absolute path of the extracted executable. Use
`["stdio", "--profile", "work"]` as its arguments. The first permitted
online call can resume a saved session. For an empty profile, complete
interactive sign-in from a separate terminal as the same Windows user.

```powershell
.\target\release\teams-mcp.exe login --profile work --allow-chat 48:notes
```

Use the [server guide](../crates/teams-mcp/README.md) to check permissions and
sign out. Use an isolated test profile for integration testing. A successful
cross-platform type check alone does not verify WebView2, SSO or the local
owner connection at runtime.
