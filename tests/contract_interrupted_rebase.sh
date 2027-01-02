#!/usr/bin/env bash
# What is on disk after an interrupted rebase.
# The deterministic method is "rebase --ignore-working-copy": the operation is
# published and the working copy is not updated. It runs in an on-disk
# workspace and in a writable projection, there also with a staged edit.
# Then one real process kill with strace for each of two windows. Those lines
# start with KILL_ATTEMPT, are not compared, and never fail the script.
# This script observes: it fails when its setup fails, not because of what it sees.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"

# setup NAME: base, then A and B beside each other above it. Leaves the shell in
# the repository, on B.
setup() {
    dir="$WORKROOT/$1"
    repo="$dir/repo" proj="$dir/proj"
    heads="$repo/.jj/repo/op_heads/heads"
    mkdir -p "$repo"
    cd "$repo"
    "$BIN" init-slice
    printf 'base\n' > base.txt
    "$BIN" commit -m base
    BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" bookmark create keep -r "$BASE"
    "$BIN" new "$BASE"
    printf 'a\n' > a.txt
    A=$("$BIN" log -r @ --no-graph -T commit_id)
    "$BIN" new "$BASE"
    printf 'b\n' > b.txt
    B=$("$BIN" log -r @ --no-graph -T commit_id)
}
# The on-disk workspace ends on C, a child of B that adds c.txt.
setup_disk() {
    setup "$1"
    "$BIN" new "$B"
    printf 'c\n' > c.txt
    "$BIN" status
    [[ $(files_of @) == b.txt,base.txt,c.txt ]]
}
# The same C, made in a writable projection.
setup_projection() {
    setup "$1"
    "$BIN" new "$BASE"
    "$BIN" project-add "$proj" --name writer --writable
    cd "$proj"
    "$BIN" new "$B"
    printf 'c\n' > "$dir/c.src"
    "$BIN" project-write c.txt "$dir/c.src"
    # log saves the staged file. status would leave it staged.
    "$BIN" log -r @ --no-graph -T commit_id > /dev/null
    [[ $(files_of @) == b.txt,base.txt,c.txt ]]
}

heads_count() { find "$heads" -type f ! -name lock | wc -l | tr -d ' '; }
heads_result() { result "$1" "$(heads_count)"; }
disk_files() { find "$repo" -mindepth 1 -maxdepth 1 ! -name .jj -printf '%f\n' | LC_ALL=C sort | paste -sd, -; }
overlay_result() {
    local word
    observe "$1" "$BIN" project-overlay-status
    word=$(json_field overlay)
    case "$word" in
        null) word=none ;;
        not_json) word=unreadable ;;
        *) word=present ;;
    esac
    result "$1" "$word"
}
# history_result KEY: divergent commits and operation heads, then a view of the
# commits and operations for the log.
history_result() {
    observe "$1: divergent" "$BIN" log --ignore-working-copy -r 'divergent()' --no-graph -T 'commit_id ++ "\n"'
    result "$1.divergent" "$(printf '%s' "$observed_out" | grep -c . || true)"
    heads_result "$1.op_heads"
    observe "$1: commits" "$BIN" log --ignore-working-copy -r 'all()' -T 'change_id.short() ++ " " ++ commit_id.short() ++ if(divergent, " divergent") ++ " files=" ++ diff.files().map(|f| f.path()).join(",") ++ "\n"'
    observe "$1: operations" "$BIN" op log --ignore-working-copy -n6 -T 'description.first_line() ++ "\n"'
}
status_result() {
    run "$1" "$BIN" status
    message_result "$1_message"
}
# interrupt KEY: publish the rebase of B and C onto A without the working copy.
interrupt() {
    before_operation=$(current_operation)
    result "$1.before.op_heads" "$(heads_count)"
    run "$1.rebase" "$BIN" rebase -s "$B" -d "$A" --ignore-working-copy
    result "$1.after.op_heads" "$(heads_count)"
}
recover_stale() {
    status_result "$1.status"
    run "$1.update_stale" "$BIN" workspace update-stale
    message_result "$1.update_stale_message"
    status_result "$1.status_after"
}

key=disk
setup_disk "$key"
result "$key.before.disk_files" "$(disk_files)"
interrupt "$key"
result "$key.after.disk_files" "$(disk_files)"
recover_stale "$key"
result "$key.updated.disk_files" "$(disk_files)"
files_result "$key.updated.wc_files" @
history_result "$key.updated"

for variant in clean staged; do
    key="projection_$variant"
    setup_projection "$key"
    if [[ $variant == staged ]]; then
        printf 'staged\n' > "$dir/d.src"
        "$BIN" project-write d.txt "$dir/d.src"
        content_result "$key.before.staged_read" "$BIN" project-read d.txt
        [[ $observed_out == staged ]]
    fi
    overlay_result "$key.before.overlay"
    interrupt "$key"
    content_result "$key.after.read_a" "$BIN" project-read a.txt
    content_result "$key.after.read_c" "$BIN" project-read c.txt
    recover_stale "$key"
    files_result "$key.updated.wc_files" @
    content_result "$key.updated.read_a" "$BIN" project-read a.txt
    content_result "$key.updated.read_c" "$BIN" project-read c.txt
    overlay_result "$key.updated.overlay"
    if [[ $variant == staged ]]; then
        content_result "$key.updated.staged_read" "$BIN" project-read d.txt
        observe "$key: commits that hold the staged file" "$BIN" log --ignore-working-copy -r 'files("d.txt")' --no-graph -T 'commit_id ++ "\n"'
        result "$key.updated.commits_with_staged_file" "$(printf '%s' "$observed_out" | grep -c . || true)"
        holder=$(head -n 1 <<< "$observed_out")
        history_result "$key.updated"
        # The way back: read the file from that commit, then restore it into @.
        content_result "$key.recover.show" "$BIN" file show --ignore-working-copy -r "$holder" d.txt
        run "$key.recover.restore" "$BIN" restore --from "$holder" d.txt
        content_result "$key.recover.staged_read" "$BIN" project-read d.txt
        files_result "$key.recover.wc_files" @
        continue
    fi
    history_result "$key.updated"
done

# kill_line TEXT: one line of the real kill attempt for the current window.
kill_line() { printf 'KILL_ATTEMPT %s %s\n' "$window" "$*"; }
# kill_output: the first lines of the last observed command.
kill_output() {
    local line
    while IFS= read -r line; do kill_line "  $line"; done \
        <<< "$(head -n 8 <<< "${observed_out//"$WORKROOT"/[work]}")"
}
# kill_end: update the working copy if it is stale, and report what is left.
kill_end() {
    observe "$window: update-stale" "$BIN" workspace update-stale
    kill_line "update-stale exit $observed_rc"
    kill_output
    observe "$window: status after update-stale" "$BIN" status
    kill_line "status after update-stale exit $observed_rc"
    kill_line "files on disk after update-stale: $(disk_files)"
    observe "$window: files of @" files_of @
    kill_line "files of @: $observed_out"
    observe "$window: divergent" "$BIN" log --ignore-working-copy -r 'divergent()' --no-graph \
        -T 'if(current_working_copy, "@", "not @") ++ " changes " ++ diff.files().map(|f| f.path()).join(",") ++ "\n"'
    kill_line "divergent commits: $(printf '%s' "$observed_out" | grep -c . || true)"
    kill_output
    kill_line "op heads at the end: $(heads_count)"
}
# look: ref-state and status, which is what a user runs next.
look() {
    observe "$window: ref-state" "$BIN" ref-state keep
    kill_line "ref-state exit $observed_rc"
    kill_output
    kill_line "op heads after ref-state: $(heads_count)"
    observe "$window: status" "$BIN" status
    kill_line "status exit $observed_rc"
    kill_output
    kill_line "op heads after status: $(heads_count)"
}
# kill_at PATH ARGUMENTS...: run the command and kill it at the unlink of PATH.
# Exit 137 means that the kill happened.
kill_at() {
    local path=$1
    shift
    if ! command -v strace > /dev/null; then
        kill_line 'not run: strace is not installed'
        return 1
    fi
    observe "$window: strace" strace -f -o "$dir/trace" -P "$path" \
        -e trace=unlink,unlinkat -e inject=unlink,unlinkat:signal=KILL "$BIN" "$@"
    observe "$window: trace" grep -E 'unlink|killed' "$dir/trace"
    if ! grep -q 'killed by SIGKILL' "$dir/trace" 2>/dev/null; then
        kill_line 'not run: no unlink of the watched path was killed'
        return 1
    fi
    kill_line 'ran: the process was killed with SIGKILL'
    kill_output
}

# Window 1: the operation head store writes the new head file, then removes the
# old one. Kill at the removal.
window=between_op_head_writes
setup_disk "$window"
old=$(find "$heads" -type f ! -name lock)
[[ $(heads_count) == 1 ]]
before_operation=$(current_operation)
if kill_at "$(realpath "$old")" rebase -s "$B" -d "$A"; then
    kill_line "op heads after the kill: $(heads_count)"
    if [[ -e $old ]]; then kill_line 'old head file: still there'; else kill_line 'old head file: removed'; fi
    kill_line "files on disk: $(disk_files)"
    look
    observe "$window: ref-state after status" "$BIN" ref-state keep
    kill_line "ref-state after status exit $observed_rc"
    kill_end
fi

# Window 2: the operation is published and the working copy is being updated.
# Rebasing only C onto A removes b.txt from disk. Kill at that removal.
window=before_working_copy_update
setup_disk "$window"
before_operation=$(current_operation)
if kill_at "$(realpath b.txt)" rebase -r @ -d "$A"; then
    if [[ $(current_operation) == "$before_operation" ]]; then
        kill_line 'operation: not published'
    else
        kill_line 'operation: published'
    fi
    kill_line "op heads after the kill: $(heads_count)"
    kill_line "files on disk: $(disk_files)"
    look
    kill_end
fi
finish interrupted_rebase
