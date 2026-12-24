#!/usr/bin/env bash
# Keep the existing local command and its optional staged workspace.
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
tag=numbered
if [[ "${1:-}" == --nightly ]]; then
    tag=nightly
    shift
fi
exec task --dir "$root" test TAG="$tag" WORKSPACE="$(cd "${1:-$root}" && pwd)"
