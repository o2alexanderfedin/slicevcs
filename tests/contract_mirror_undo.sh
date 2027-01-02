#!/usr/bin/env bash
# The local Git mirror after an undo of a published bookmark move.
# Plain and packed trees, mode full, local destinations only.
# This script observes: it fails when its setup fails, not because of what it sees.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"
# As in tests/git_native_mirror.sh: no system or user Git configuration.
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME='Original Author' GIT_AUTHOR_EMAIL=original@example.invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"

# setup NAME MODE: commits a and b, both synced to a new mirror.
setup() {
    dir="$WORKROOT/$1"
    mirror="$dir/mirror.git"
    local flags=() version=1
    if [[ $2 == packed ]]; then
        flags=(--packed-trees)
        version=4
    fi
    mkdir -p "$dir/repo"
    cd "$dir/repo"
    "$BIN" init-slice "${flags[@]}"
    grep -qx "version=$version" .jj/repo/store/slicevcs-format
    printf 'a\n' > f
    "$BIN" commit -m a
    A=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" bookmark create main -r "$A"
    "$BIN" mirror configure "$mirror" --bookmark main --mode full
    "$BIN" mirror enable
    "$BIN" mirror sync
    GIT_A=$(git --git-dir="$mirror" rev-parse main)
    printf 'b\n' > f
    "$BIN" commit -m b
    B=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" bookmark set main -r "$B"
    "$BIN" mirror sync
    GIT_B=$(git --git-dir="$mirror" rev-parse main)
    [[ $GIT_A != "$GIT_B" ]]
}
undo_move() {
    observe 'operations before undo' "$BIN" op log --no-graph -n3 -T 'description.first_line() ++ "\n"'
    observe 'undo' "$BIN" undo
    result "$1.undo_exit" "$observed_rc"
    observe 'operations after undo' "$BIN" op log --no-graph -n3 -T 'description.first_line() ++ "\n"'
}

# git_result KEY DIRECTORY: which synced commit the Git ref names.
git_result() {
    local word=other
    observe "$1" git --git-dir="$2" rev-parse --verify main
    case "$observed_out" in
        "$GIT_A") word=a ;;
        "$GIT_B") word=b ;;
    esac
    if [[ $observed_rc != 0 ]]; then word=absent; fi
    result "$1" "$word"
}
# native_result KEY: which commit the native bookmark names.
native_result() {
    local word=other
    observe "$1" "$BIN" log --ignore-working-copy -r main --no-graph -T commit_id
    case "$observed_out" in
        "$A") word=a ;;
        "$B") word=b ;;
    esac
    result "$1" "$word"
}
sync_result() {
    run "$1.sync" "$BIN" mirror sync
    if [[ $observed_rc == 0 ]]; then
        result "$1.sync_state" "$(json_field state)"
    else
        message_result "$1.sync_message"
    fi
}
worker_result() {
    run "$1.worker_once" "$BIN" mirror worker --once
    result "$1.worker_state" "$(json_field state)"
    if [[ $(json_field failure.kind) != null ]]; then
        result "$1.worker_failure" "$(json_field failure.kind)"
        message_result "$1.worker_message"
    fi
}
outbox_result() {
    run "$1.outbox" "$BIN" mirror outbox
    result "$1.outbox_state" "$(json_field intent.state)"
}
# map_result KEY: the receipt in the mirror folder.
map_result() {
    local word
    observe "$1: map file" cat "$mirror/SLICEVCS_MIRROR_MAP_V1.json"
    word=$(json_field published)
    case "$word" in
        "$GIT_A") word=a ;;
        "$GIT_B") word=b ;;
        null) ;;
        *) word=other ;;
    esac
    result "$1.map_published" "$word"
    word=$(json_field pending)
    if [[ $word != null ]]; then word=set; fi
    result "$1.map_pending" "$word"
}
# fail_after_undo KEY: what a user sees and does before looking for a way out.
fail_after_undo() {
    undo_move "$1"
    sync_result "$1"
    worker_result "$1"
}

for mode in plain packed; do
    key="$mode"
    setup "$key" "$mode"
    git_result "$key.before_git_ref" "$mirror"
    native_result "$key.before_bookmark"
    undo_move "$key"
    observe 'bookmark list' "$BIN" bookmark list
    native_result "$key.bookmark"
    run "$key.status" "$BIN" mirror status
    result "$key.status_state" "$(json_field state)"
    sync_result "$key"
    worker_result "$key"
    outbox_result "$key"
    git_result "$key.git_ref" "$mirror"
    map_result "$key"

    key="$mode.redo"
    setup "$key" "$mode"
    fail_after_undo "$key.setup"
    run "$key.command" "$BIN" redo
    native_result "$key.bookmark"
    sync_result "$key"
    worker_result "$key"
    outbox_result "$key"
    git_result "$key.git_ref" "$mirror"

    key="$mode.new_destination"
    setup "$key" "$mode"
    fail_after_undo "$key.setup"
    run "$key.disable" "$BIN" mirror disable
    run "$key.configure" "$BIN" mirror configure "$dir/mirror2.git" --bookmark main --mode full
    run "$key.enable" "$BIN" mirror enable
    sync_result "$key"
    worker_result "$key"
    outbox_result "$key"
    git_result "$key.new_git_ref" "$dir/mirror2.git"
    git_result "$key.old_git_ref" "$mirror"
done
finish mirror_undo
