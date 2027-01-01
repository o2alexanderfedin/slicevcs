#!/usr/bin/env bash
# A pooled overlay holds a staged edit while its base is rewritten or hidden.
# Formats 5 and 6. No mount is needed.
# This script observes: it fails when its setup fails, not because of what it sees.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"

# setup NAME MODE: a new pool, repository and bound overlay with one staged edit.
setup() {
    dir="$WORKROOT/$1"
    stage="$dir/stage"
    local flags=() version=5
    if [[ $2 == packed ]]; then
        flags=(--packed-trees)
        version=6
    fi
    mkdir -p "$dir/repo"
    "$BIN" pool-init "$dir/pool"
    cd "$dir/repo"
    "$BIN" init-slice --pool "$dir/pool" "${flags[@]}"
    grep -qx "version=$version" .jj/repo/store/slicevcs-format
    printf 'base\n' > f.txt
    "$BIN" commit -m base
    BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" bookmark create keep -r "$BASE"
    "$BIN" overlay-init "$BASE" "$stage" --bookmark keep
    printf 'staged\n' > "$dir/new.txt"
    "$BIN" overlay-put "$stage" f.txt "$dir/new.txt"
    [[ $("$BIN" overlay-read "$stage" f.txt) == staged ]]
    before_operation=$(current_operation)
}
change() {
    case $1 in
        none) return ;;
        describe | describe_undo) observe 'describe the base' "$BIN" describe -r "$BASE" -m rewritten ;;
        abandon) observe 'abandon the base' "$BIN" abandon "$BASE" ;;
        unrelated)
            printf 'other\n' > g.txt
            observe 'one unrelated commit' "$BIN" commit -m unrelated
            ;;
    esac
    result "$key.change_exit" "$observed_rc"
    if [[ $1 == describe_undo ]]; then run "$key.undo" "$BIN" undo; fi
}

# bookmark_head NAME: set head from ref-state, "null" if there is no bookmark.
bookmark_head() {
    observe "ref-state $1" "$BIN" ref-state "$1"
    head=$(json_field head)
}
# base_result KEY: whether the old base is visible, and where keep points.
base_result() {
    local word=other head
    observe "$1: old base" "$BIN" log --ignore-working-copy -r "$BASE" --no-graph -T 'if(hidden, "hidden", "visible")'
    case "$observed_out" in
        hidden | visible) word=$observed_out ;;
    esac
    result "$1.base" "$word"
    bookmark_head keep
    case "$head" in
        "$BASE") word=old_base ;;
        null) word=absent ;;
        not_json) word=unreadable ;;
        *) word=other_commit ;;
    esac
    result "$1.keep" "$word"
}
# read_publish KEY REQUEST_ID: read the staged file, then try to publish it.
read_publish() {
    content_result "$1.overlay_read" "$BIN" overlay-read "$stage" f.txt
    message_result "$1.overlay_read_message"
    run "$1.publish" "$BIN" overlay-publish "$stage" --message m --request-id "$2"
    message_result "$1.publish_message"
}
# records_result KEY: whether the staged bytes are still in the overlay folder.
records_result() {
    local word=absent file
    while IFS= read -r -d '' file; do
        if tail -c +3 "$file" | cmp -s - "$dir/new.txt"; then word=present; fi
    done < <(find "$stage/records" -type f -name entry -print0)
    result "$1" "$word"
}
# restage KEY: copy the staged bytes out, and publish them from a new overlay on
# the current head of keep (of hold, if keep is gone).
restage() {
    local key=$1.restage bookmark=keep head
    bookmark_head keep
    if [[ $head == null ]]; then
        bookmark=hold
        bookmark_head hold
    fi
    result "$key.bookmark" "$bookmark"
    run "$key.copy_out" bash -c '"$1" overlay-read "$2" f.txt > "$3"' _ "$BIN" "$stage" "$dir/saved.txt"
    run "$key.overlay_init" "$BIN" overlay-init "$head" "$dir/stage2" --bookmark "$bookmark"
    run "$key.overlay_put" "$BIN" overlay-put "$dir/stage2" f.txt "$dir/saved.txt"
    run "$key.publish" "$BIN" overlay-publish "$dir/stage2" --message m --request-id restage
    message_result "$key.publish_message"
    content_result "$key.published_file" "$BIN" file show --ignore-working-copy -r "$bookmark" f.txt
}

for mode in plain packed; do
    for variant in none describe abandon unrelated describe_undo; do
        key="$mode.$variant"
        setup "$key" "$mode"
        change "$variant"
        base_result "$key"
        read_publish "$key" r1
        records_result "$key.staged_bytes"
        # "none" is the control: the same setup publishes when nothing changed.
        if [[ $variant == none ]]; then
            base_result "$key.after_publish"
            continue
        fi

        key="$mode.$variant.hold"
        setup "$key" "$mode"
        change "$variant"
        run "$key.bookmark_create" "$BIN" bookmark create hold -r "$BASE"
        read_publish "$key" r2
        records_result "$key.staged_bytes"
        restage "$key"

        key="$mode.$variant.op_restore"
        setup "$key" "$mode"
        change "$variant"
        run "$key.command" "$BIN" op restore "$before_operation"
        base_result "$key"
        read_publish "$key" r3
        records_result "$key.staged_bytes"
    done
done

# No command lists the staged paths: these are all the overlay commands.
observe 'overlay commands in the help' "$BIN" --help
result commands.overlay "$(printf '%s\n' "$observed_out" | grep -oE 'overlay-[a-z]+' | LC_ALL=C sort -u | paste -sd, -)"
finish overlay_rewrite
