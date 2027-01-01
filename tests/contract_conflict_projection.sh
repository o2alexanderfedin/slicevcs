#!/usr/bin/env bash
# A projected workspace gets a conflicted commit as its working-copy commit.
# Two triggers, two tree modes, then each way out on a new setup. The triggers
# are watched with a real FUSE mount.
# This script observes: it fails when its setup fails, not because of what it sees.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"
test -c /dev/fuse

mpid='' mnt='' mount_log=''
unmount() {
    if [[ -n $mnt ]] && mountpoint -q "$mnt"; then fusermount3 -u "$mnt" || true; fi
    if [[ -n $mpid ]]; then
        kill "$mpid" 2>/dev/null || true
        wait "$mpid" || true
    fi
    mpid='' mnt=''
}
cleanup() {
    local status=$?
    unmount
    if [[ $status != 0 && -n $mount_log ]]; then observe 'mount log' cat "$mount_log"; fi
    exit "$status"
}
trap cleanup EXIT
mount_projection() {
    mnt="$dir/mount" mount_log="$dir/mount.log"
    mkdir "$mnt"
    "$BIN" project-mount "$mnt" --writable > "$mount_log" 2>&1 &
    mpid=$!
    for _ in $(seq 1 100); do
        if mountpoint -q "$mnt"; then break; fi
        kill -0 "$mpid"
        sleep 0.2
    done
    mountpoint -q "$mnt"
}

# setup NAME MODE TRIGGER: a new repository and writable projection in a new
# folder. Commits A and B change the same line. Leaves the shell in the
# projection. For the "new" trigger its commit is a new one above the base; for
# the "rebase" trigger its commit is B itself.
setup() {
    dir="$WORKROOT/$1"
    repo="$dir/repo" proj="$dir/proj"
    state="$proj/.jj/working_copy/projection.json"
    local flags=() version=1
    if [[ $2 == packed ]]; then
        flags=(--packed-trees)
        version=4
    fi
    mkdir -p "$repo"
    cd "$repo"
    "$BIN" init-slice "${flags[@]}"
    grep -qx "version=$version" .jj/repo/store/slicevcs-format
    printf 'base\n' > f.txt
    "$BIN" commit -m base
    BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" new "$BASE"
    printf 'left\n' > f.txt
    A=$("$BIN" log -r @ --no-graph -T commit_id)
    "$BIN" new "$BASE"
    printf 'right\n' > f.txt
    B=$("$BIN" log -r @ --no-graph -T commit_id)
    "$BIN" new "$BASE"
    "$BIN" project-add "$proj" --name writer --writable
    cd "$proj"
    if [[ $3 == new ]]; then
        "$BIN" new "$BASE"
        start=base
    else
        "$BIN" edit "$B"
        start=right
    fi
    [[ $("$BIN" project-read f.txt) == "$start" ]]
    before_operation=$(current_operation)
}
# trigger_command TRIGGER: either a merge made in the projection, or a rebase of
# the projection's commit made from the main workspace.
trigger_command() {
    if [[ $1 == new ]]; then
        observe 'trigger: new A B in the projection' "$BIN" new "$A" "$B"
    else
        cd "$repo"
        observe 'trigger: rebase of writer@ from the main workspace' "$BIN" rebase -r 'writer@' -d "$A"
        cd "$proj"
    fi
}

state_field() { python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$state" "$1"; }
# state_result PREFIX: the saved state against the current operation.
state_result() {
    local saved current word=other
    observe "$1: projection.json" cat "$state"
    saved=$(state_field operation)
    current=$(current_operation)
    if [[ "$saved" == "$current" ]]; then word=current
    elif [[ "$saved" == "$before_operation" ]]; then word=before_trigger
    fi
    result "${1}_state_version" "$(state_field version)"
    result "${1}_state_operation" "$word"
}
# after_result KEY: whether status and project-read work, and what writer@ is.
after_result() {
    run "$1.status" "$BIN" status
    message_result "$1.status_message"
    content_result "$1.project_read" "$BIN" project-read f.txt
    conflict_result "$1.head" 'writer@'
}

# The trigger, with the same readings before it as a control.
observe_trigger() {
    local key="$1.$2"
    setup "$key" "$1" "$2"
    mount_projection
    observe "$key: mount type" findmnt -n -o FSTYPE "$mnt"
    result "$key.before_mount_type" "${observed_out%%.*}"
    state_result "$key.before"
    conflict_result "$key.before_head" 'writer@'
    [[ $observed_out == clean ]]
    content_result "$key.before_mount_read" timeout 30 cat "$mnt/f.txt"
    [[ $observed_out == "$start" ]]

    trigger_command "$2"
    result "$key.trigger_exit" "$observed_rc"
    message_result "$key.trigger_message"
    state_result "$key.after"
    conflict_result "$key.after_head" 'writer@'
    run "$key.status" "$BIN" status
    message_result "$key.status_message"
    content_result "$key.project_read" "$BIN" project-read f.txt
    content_result "$key.mount_read" timeout 30 cat "$mnt/f.txt"
    unmount
}

# recover MODE TRIGGER WAY: one way out, on a new setup after the trigger.
recover() {
    local key="$1.$2.$3"
    setup "$key" "$1" "$2"
    trigger_command "$2"
    observe "$key: head after the trigger" "$BIN" log --ignore-working-copy -r 'writer@' --no-graph -T 'if(conflict, "conflict", "clean")'
    [[ $observed_out == conflict ]]
    case $3 in
        update_stale)
            run "$key.command" "$BIN" workspace update-stale
            message_result "$key.command_message"
            ;;
        undo)
            run "$key.command" "$BIN" undo
            message_result "$key.command_message"
            ;;
        undo_ignore)
            run "$key.command" "$BIN" undo --ignore-working-copy
            message_result "$key.command_message"
            ;;
        main_undo)
            cd "$repo"
            run "$key.command" "$BIN" undo
            message_result "$key.command_message"
            cd "$proj"
            ;;
        op_restore)
            run "$key.command" "$BIN" op restore "$before_operation" --ignore-working-copy
            message_result "$key.command_message"
            ;;
        new_ignore)
            run "$key.command" "$BIN" new "$A" --ignore-working-copy
            message_result "$key.command_message"
            run "$key.update_stale" "$BIN" workspace update-stale
            message_result "$key.update_stale_message"
            ;;
        abandon)
            cd "$repo"
            run "$key.command" "$BIN" abandon -r 'writer@'
            message_result "$key.command_message"
            cd "$proj"
            run "$key.update_stale" "$BIN" workspace update-stale
            message_result "$key.update_stale_message"
            ;;
        resolve)
            cd "$repo"
            run "$key.command" "$BIN" new 'writer@'
            printf 'resolved\n' > f.txt
            run "$key.squash" "$BIN" squash
            cd "$proj"
            run "$key.update_stale" "$BIN" workspace update-stale
            message_result "$key.update_stale_message"
            ;;
    esac
    after_result "$key"
}

for mode in plain packed; do
    for trigger in new rebase; do
        observe_trigger "$mode" "$trigger"
        ways=(update_stale undo undo_ignore op_restore new_ignore abandon resolve)
        # Only a change made in the main workspace can be undone from there.
        if [[ $trigger == rebase ]]; then ways+=(main_undo); fi
        for way in "${ways[@]}"; do
            recover "$mode" "$trigger" "$way"
        done
    done
done
finish conflict_projection
