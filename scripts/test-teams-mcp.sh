#!/usr/bin/env bash
# Run from the checkout or against the staged server sources.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "${1:-$root}"
export CARGO_NET_OFFLINE=true

cargo fmt -p mcp -p teams-mcp --check
cargo build --locked
dependencies=$(cargo tree --locked --workspace --all-features --edges normal --prefix none)
if grep -E '^(app|app-.*|agents|gpui.*|calling|.*webrtc.*|axum|rrule|chrono-tz|quick-xml|keyring|zbus) v' <<< "$dependencies" >&2; then
    echo "Unexpected desktop, HTTP server or calendar dependency in the server workspace." >&2
    exit 1
fi

cargo test --locked --workspace --no-fail-fast
node --test crates/chatsvc/tests/trouter_observer.mjs crates/session/tests/file_transfer.mjs
