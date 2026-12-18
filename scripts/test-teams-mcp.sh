#!/usr/bin/env bash
# Run from the checkout or against the staged server sources.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
rust_host="$(rustc -vV | sed -n 's/^host: //p')"
if [[ "$(uname -sm)" != "Darwin arm64" || "$rust_host" != "aarch64-apple-darwin" ]]; then
    echo "Server tests require macOS on Apple Silicon and native aarch64-apple-darwin Rust." >&2
    exit 1
fi
python3 -B -m unittest discover -s "$root/scripts" -p 'test_*.py'
menu_temp="$(mktemp -d)"
trap 'rm -rf "$menu_temp"' EXIT
swift=(xcrun swiftc -target arm64-apple-macosx14.0 -parse-as-library)
"${swift[@]}" -typecheck "$root"/macos/*.swift
"${swift[@]}" "$root"/macos/{Status,ClientSetup,Permissions,ConversationPicker,MessageReview,Panel,Tests/MenuTests}.swift -o "$menu_temp/MenuTests"
cd "${1:-$root}"
export CARGO_NET_OFFLINE=true

cargo fmt -p mcp -p teams-mcp --check
cargo build --locked
"$menu_temp/MenuTests" --helper "${CARGO_TARGET_DIR:-$PWD/target}/debug/teams-mcp"
dependencies=$(cargo tree --locked --workspace --all-features --edges normal --prefix none)
if grep -E '^(app|app-.*|agents|gpui.*|calling|.*webrtc.*|axum|rrule|chrono-tz|quick-xml|keyring|zbus|webview|webview2-.*|windows-sys) v' <<< "$dependencies" >&2; then
    echo "Unexpected desktop, Windows, Axum or calendar dependency in the server workspace." >&2
    exit 1
fi

cargo test --locked --workspace --no-fail-fast
node --test crates/chatsvc/tests/trouter_observer.mjs crates/session/tests/file_transfer.mjs
