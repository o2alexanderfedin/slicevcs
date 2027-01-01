#!/usr/bin/env bash
# A projected workspace gets a conflicted commit, with a real FUSE mount.
# This script observes: it fails when its setup fails, not because of what it sees.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"
test -c /dev/fuse

repo="$WORKROOT/repo" proj="$WORKROOT/proj" mnt="$WORKROOT/mount"
state="$proj/.jj/working_copy/projection.json"
mkdir "$repo" "$mnt"
cd "$repo"
"$BIN" init-slice
printf 'base\n' > f.txt
"$BIN" commit -m base
BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" new "$BASE"
printf 'left\n' > f.txt
A=$("$BIN" log -r @ --no-graph -T commit_id)
"$BIN" new "$BASE"
printf 'right\n' > f.txt
B=$("$BIN" log -r @ --no-graph -T commit_id)
"$BIN" project-add "$proj" --name writer --writable
cd "$proj"
"$BIN" new "$BASE"

"$BIN" project-mount "$mnt" --writable > "$WORKROOT/logs/mount.log" 2>&1 &
mpid=$!
cleanup() {
    local status=$?
    if mountpoint -q "$mnt"; then fusermount3 -u "$mnt" || true; fi
    kill "$mpid" 2>/dev/null || true
    wait "$mpid" || true
    if [[ $status != 0 ]]; then observe 'mount log' cat "$WORKROOT/logs/mount.log"; fi
    exit "$status"
}
trap cleanup EXIT
for _ in $(seq 1 100); do
    if mountpoint -q "$mnt"; then break; fi
    kill -0 "$mpid"
    sleep 0.2
done
mountpoint -q "$mnt"

current_operation() { "$BIN" op log --ignore-working-copy --no-graph -n1 -T id; }
state_field() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$state" "$1"; }
# state_result PREFIX: the saved state against the current operation.
state_result() {
    local saved current word=other
    observe "$1: projection.json" cat "$state"
    saved=$(state_field operation)
    observe "$1: current operation" current_operation
    current=$observed_out
    if [[ "$saved" == "$current" ]]; then word=current
    elif [[ "$saved" == "$before_operation" ]]; then word=before_trigger
    fi
    result "$1_state_version" "$(state_field version)"
    result "$1_state_operation" "$word"
}
# read_result KEY COMMAND...: read f.txt and record which side it shows.
read_result() {
    local key=$1 word=none
    shift
    observe "$key" "$@"
    if [[ $observed_rc == 0 ]]; then
        case "$observed_out" in
            base | left | right) word=$observed_out ;;
            *) word=other ;;
        esac
    fi
    result "${key}_exit" "$observed_rc"
    result "${key}_content" "$word"
}
# message_result KEY: a short word for the message of the last observed command.
message_result() {
    local word=other
    case "$observed_out" in
        *'unresolved root: projection supports resolved trees only'*) word=unresolved_root ;;
        *stale*) word=stale ;;
        *conflict*) word=mentions_conflict ;;
    esac
    result "$1" "$word"
}

# The same readings before the trigger, as a control.
observe 'mount type' findmnt -n -o FSTYPE "$mnt"
result before_mount_type "${observed_out%%.*}"
before_operation=$(current_operation)
state_result before
read_result before_project_read "$BIN" project-read f.txt
[[ $observed_out == base ]]
read_result before_mount_read timeout 30 cat "$mnt/f.txt"
[[ $observed_out == base ]]

# Trigger: a merge of two changes to the same line, made in the projection.
observe 'new A B' "$BIN" new "$A" "$B"
result new_exit "$observed_rc"
message_result new_message
state_result after
observe 'head commit' "$BIN" log --ignore-working-copy -r @ --no-graph -T 'if(conflict, "conflict", "clean")'
result after_head_exit "$observed_rc"
case "$observed_out" in
    conflict | clean) result after_head "$observed_out" ;;
    *) result after_head other ;;
esac
observe 'status' "$BIN" status
result status_exit "$observed_rc"
message_result status_message
read_result project_read "$BIN" project-read f.txt
read_result mount_read timeout 30 cat "$mnt/f.txt"
finish conflict_projection
