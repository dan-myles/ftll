#!/usr/bin/env bash
# The composer end to end against a real `opencode serve` on opencode/big-pickle: queue a message
# behind a running one, steer one into a run, attach a file and @-mention another, /clear, and the
# model list and file search. Needs `opencode` 2.x on PATH and network access.
set -euo pipefail
cd "$(dirname "$0")/.."
opencode --version
export FTLL_KEYCHAIN=file
picker=choose_effort_then_send_multiline_markdown_on_the_gateway
case "${1:-}" in
    --mentions) check=e2e_composer::the_gateway_reads_a_thread_picked_with_a_project_and_model ;;
    --picker) check="e2e_composer::$picker" ;;
    --gateway) check=e2e_composer::the_composer_gaps_on_the_gateway ;;
    --move) check=routing::the_app_moves_after_each_accepted_send ;;
    --pulls) check=e2e_composer::the_app_inserts_a_real_pull_reference_without_sending ;;
    --review) check=e2e_composer::the_app_reviews_a_merged_pull_without_posting ;;
    *)
        # Run the gateway checks by default when this machine has the test account.
        skip=(--skip the_gateway_reads_a_thread_picked_with_a_project_and_model --skip move_a_draft_between_checkouts_and_recall_it_after_sending --skip "$picker" --skip the_app_inserts_a_real_pull_reference_without_sending --skip the_app_reviews_a_merged_pull_without_posting)
        if [[ -f "$HOME/.ftll-coord/secrets/e2e-gateway.env" ]]; then
            cargo build -p ftll-desktop -p ftll-cli
        else
            skip+=(--skip the_composer_gaps_on_the_gateway)
        fi
        exec cargo test -p ftll-cli --test it e2e_composer:: -- --ignored --nocapture "${skip[@]}"
        ;;
esac
cargo build -p ftll-desktop -p ftll-cli
exec cargo test -p ftll-cli --test it "$check" -- --exact --ignored --nocapture
