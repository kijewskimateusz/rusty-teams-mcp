#!/usr/bin/env bash
# Run one Ubuntu suite after cargo fetch --locked --target <host>.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "${2:-$root}"
export CARGO_NET_OFFLINE=true
export TEAMS_MCP_LINUX_TESTS=1

case "$1" in
    rust)
        cargo test --locked --workspace --exclude teams-mcp --no-fail-fast
        cargo test --locked -p teams-mcp --lib --bins -- --skip browser_session::
        cargo test --locked -p teams-mcp --doc
        ;;
    security)
        log=$(mktemp)
        trap 'rm -f "$log"' EXIT
        cargo test --locked -p teams-mcp --lib browser_session:: -- --format pretty | tee "$log"
        # A renamed filter or ignored regression must not give a green empty run.
        for test in revocation_blocks_an_in_flight_page_even_if_the_same_grant_is_restored \
            history::server_search_filters_before_paging_and_distinguishes_failure_from_zero_hits \
            history::a_denial_blocks_previously_cached_data_and_access_changes_erase_it \
            events::http_waits_end_on_cancellation_or_session_close_without_blocking_reads \
            menu::closing_one_http_session_keeps_the_review_and_other_reader_alive \
            changes::review_is_exactly_once_and_never_stores_bodies_or_keys \
            changes::rejection_and_revocation_never_send \
            changes::review::owner_can_choose_a_later_request_while_teams_is_busy \
            changes::review::declining_the_middle_request_leaves_both_neighbors_pending_and_sends_nothing \
            changes::review::tied_arrivals_stay_in_order_and_expiry_never_redirects_a_selection \
            changes::review::changed_one_to_one_recipient_never_sends_even_with_the_same_name \
            changes::review::send_to_a_group_after_a_membership_change_but_keep_explicit_mentions_valid \
            changes::review::channel_post_keeps_its_address_when_membership_changes \
            changes::review::reply_quotes_current_original_and_requires_the_same_message \
            changes::transfers::file_review_binds_name_and_digest_then_shares_only_with_actual_chat_members \
            changes::owner_socket_approves_the_exact_request_from_the_real_mcp_router; do
            grep -Fxq "test browser_session::$test ... ok" "$log" || {
                echo "Missing required test: $test" >&2
                exit 1
            }
        done
        ;;
    integration)
        cargo test --locked -p teams-mcp --test '*' --no-fail-fast
        cargo test --locked -p teams-mcp --features nightly --test http
        # The cached test build must not turn a normal Linux build into a success.
        unset TEAMS_MCP_LINUX_TESTS
        log=$(mktemp)
        trap 'rm -f "$log"' EXIT
        if cargo build --locked -p teams-mcp >"$log" 2>&1 || ! grep -Fq 'teams-mcp requires macOS on Apple Silicon' "$log"; then
            cat "$log" >&2
            exit 1
        fi
        ;;
    formatting)
        packages=$(cargo metadata --locked --offline --format-version 1 --no-deps |
            python3 -c 'import json, sys
for package in json.load(sys.stdin)["packages"]:
    print(package["name"])')
        format_args=()
        while IFS= read -r package; do
            format_args+=(-p "$package")
        done <<< "$packages"
        cargo fmt "${format_args[@]}" --check
        python3 -B "$root/scripts/check-dependencies.py"
        ;;
    clippy)
        cargo clippy --locked --offline --workspace --all-targets --all-features
        ;;
    *) echo "Expected rust, security, integration, formatting or clippy" >&2; exit 2 ;;
esac
