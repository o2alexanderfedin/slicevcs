#!/usr/bin/env bash
# Refusals of the native commands: the wrong kind of repository or workspace,
# two operation heads, a conflicted commit, and pooled overlay staging.
# Each refusal must give its text and change no reference, operation or staged
# edit. This script asserts: it prints no RESULT lines. No mount is made.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME='Original Author' GIT_AUTHOR_EMAIL=original@example.invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"

commit_of() { "$BIN" log --ignore-working-copy -r "$1" --no-graph -T commit_id; }
# two_sides: a base commit, two edits of one line, and a merge with a conflict.
two_sides() {
    local left
    mkdir sub
    printf 'base\n' > f.txt
    printf 'nested\n' > sub/n.txt
    "$BIN" commit -m base
    BASE=$(commit_of '@-')
    printf 'left\n' > f.txt
    "$BIN" commit -m left
    left=$(commit_of '@-')
    "$BIN" new "$BASE"
    printf 'right\n' > f.txt
    "$BIN" commit -m right
    "$BIN" new "$left" "$(commit_of '@-')"
    CONFLICTED=$(commit_of @)
    [[ $("$BIN" log --ignore-working-copy -r @ --no-graph -T 'if(conflict, "conflict", "clean")') == conflict ]]
}

echo '=== a repository without the native store'
git init -q --object-format=sha1 -b main "$WORKROOT/source"
printf 'file\n' > "$WORKROOT/source/file"
git -C "$WORKROOT/source" add file
git -C "$WORKROOT/source" commit -qm source
git clone -q --mirror "$WORKROOT/source" "$WORKROOT/source.git"
"$BIN" debug init-simple "$WORKROOT/simple"
cd "$WORKROOT/simple"
printf 'file\n' > file
"$BIN" commit -m simple
"$BIN" status
watched=("$PWD/.jj/repo" "$PWD/.jj/working_copy")
native='Not a native SliceVCS repository'
refused 'native-ignore-enable' 'Native ignore migration requires a native SliceVCS repository' "$BIN" native-ignore-enable
refused 'verify-git-import' "$native" "$BIN" verify-git-import "$WORKROOT/source.git"
refused 'export-git' "$native" "$BIN" export-git "$WORKROOT/export.git" --imported-history-only
refused 'mirror configure' "$native" "$BIN" mirror configure "$WORKROOT/mirror.git" --bookmark main
refused 'mirror sync' "$native" "$BIN" mirror sync
refused 'mount-revision' "$native" "$BIN" mount-revision "$(commit_of '@-')" "$WORKROOT/simple-mount"
refused 'ref-state' "$native" "$BIN" ref-state main
refused 'retention-inventory' "$native" "$BIN" retention-inventory
watched=("$PWD/.jj/repo")
refused 'project-add' 'Source repository must use SliceFS content backend' "$BIN" project-add "$WORKROOT/simple-view"
for path in export.git mirror.git simple-mount simple-view; do
    if [[ -e $WORKROOT/$path ]]; then wrong "a refused command made $path"; fi
done
# The native guard for maintenance does not apply to this store.
accepted 'util gc' "$BIN" util gc

echo '=== a native workspace'
mkdir "$WORKROOT/native"
cd "$WORKROOT/native"
"$BIN" init-slice
two_sides
"$BIN" status
watched=("$PWD/.jj/repo" "$PWD/.jj/working_copy")
refused 'old operation: native-ignore-enable' 'Native ignore migration requires the current operation' \
    "$BIN" native-ignore-enable --at-op @-
refused 'old operation: retention-inventory' '--at-op is unsupported' "$BIN" retention-inventory --at-op @-
refused 'conflict: mount-revision' 'Unresolved conflict tree cannot be projected' \
    "$BIN" mount-revision "$CONFLICTED" "$WORKROOT/mount"
refused 'standalone: mount-pooled-revision' 'not a native pooled repository' \
    "$BIN" mount-pooled-revision "$BASE" "$WORKROOT/mount"
for command in 'project-overlay-status' 'project-remove f.txt' 'project-read f.txt' \
    'project-write f.txt f.txt' 'project-mount mount'; do
    read -ra argv <<< "$command"
    refused "disk workspace: ${argv[0]}" 'Not a projected workspace' "$BIN" "${argv[@]}"
done
mkdir "$WORKROOT/full"
printf 'keep\n' > "$WORKROOT/full/keep"
watched=("$PWD/.jj/repo" "$WORKROOT/full")
refused 'project-add to a used folder' 'Projection control directory must be empty' "$BIN" project-add "$WORKROOT/full"
refused 'project-add with a used name' 'Empty or duplicate workspace name' \
    "$BIN" project-add "$WORKROOT/duplicate" --name default

echo '=== a projected workspace'
"$BIN" new "$BASE"
"$BIN" project-add "$WORKROOT/view" --name view
cd "$WORKROOT/view"
"$BIN" new "$BASE"
accepted 'project-read' "$BIN" project-read f.txt
equal 'project-read' "$observed_out" base
watched=("$WORKROOT/native/.jj/repo" "$PWD")
refused 'projected: native-ignore-enable' 'Native automatic ignore rules apply to local disk workspaces' \
    "$BIN" native-ignore-enable
refused 'project-write from a folder' 'Source must be a regular file' "$BIN" project-write f.txt "$WORKROOT/full"
refused 'project-read of a folder' 'Not a regular file' "$BIN" project-read sub
cd "$WORKROOT/native"

echo '=== two operation heads'
"$BIN" mirror configure "$WORKROOT/mirror.git" --bookmark main
"$BIN" status
heads="$PWD/.jj/repo/op_heads/heads"
previous=$("$BIN" op log --ignore-working-copy --no-graph -n2 -T 'id ++ "\n"' | tail -n1)
[[ ${#previous} == 128 && ! -e $heads/$previous ]]
: > "$heads/$previous"
watched=("$PWD/.jj/repo" "$PWD/.jj/working_copy")
several='Repository has multiple or missing operation heads'
refused 'two heads: export-git' "$several" "$BIN" export-git "$WORKROOT/export.git" --imported-history-only
refused 'two heads: mount-revision' "$several" "$BIN" mount-revision "$BASE" "$WORKROOT/mount"
# The observer goes on: it reports the error and never sends.
accepted 'two heads: mirror watch' "$BIN" mirror watch --observations 1
field_is 'two heads: mirror watch' state observation_error
field_is 'two heads: mirror watch' sender_supported False
if [[ -e .jj/repo/git-mirror-outbox-v1.json ]]; then wrong 'an intent was saved with two operation heads'; fi
rm "$heads/$previous"

echo '=== pooled overlays'
"$BIN" pool-init "$WORKROOT/pool"
mkdir "$WORKROOT/pooled"
cd "$WORKROOT/pooled"
"$BIN" init-slice --pool "$WORKROOT/pool"
two_sides
"$BIN" bookmark create keep -r "$BASE"
stage="$WORKROOT/stage"
"$BIN" overlay-init "$BASE" "$stage" --bookmark keep
watched=("$PWD/.jj/repo" "$stage")
refused 'conflict: mount-pooled-revision' 'unresolved conflict tree cannot be projected' \
    "$BIN" mount-pooled-revision "$CONFLICTED" "$WORKROOT/mount"
# A put or a delete can stage only a regular file in a folder of the base.
new="$WORKROOT/new.txt"
same="$WORKROOT/same.txt"
printf 'staged\n' > "$new"
printf 'base\n' > "$same"
refused 'put below a file' 'staging parent must already be a directory in the base' "$BIN" overlay-put "$stage" f.txt/x "$new"
refused 'put over a folder' 'overlay supports regular files only' "$BIN" overlay-put "$stage" sub "$new"
refused 'delete a folder' 'overlay supports regular files only' "$BIN" overlay-delete "$stage" sub

# read_is LABEL TEXT: the overlay file f.txt.
read_is() {
    accepted "$1" "$BIN" overlay-read "$stage" f.txt
    equal "$1" "$observed_out" "$2"
}
record="$stage/records/p-$(printf 'f.txt' | od -An -tx1 | tr -d ' \n')"
"$BIN" overlay-put "$stage" f.txt "$new"
[[ -f $record/entry ]]
read_is 'staged bytes' staged
rm "$record/entry"
read_is 'a record folder without a record' base
mkdir "$record/entry"
refused 'a folder as the record' 'expected regular overlay file' "$BIN" overlay-read "$stage" f.txt
refused 'put over a folder record' 'expected regular overlay file' "$BIN" overlay-put "$stage" f.txt "$new"
rmdir "$record/entry" "$record"
printf 'x' > "$record"
refused 'a file as the record folder' 'invalid staging path directory' "$BIN" overlay-read "$stage" f.txt
rm "$record"

"$BIN" overlay-put "$stage" new.txt "$new"
accepted 'delete a staged new file' "$BIN" overlay-delete "$stage" new.txt
accepted 'delete it again' "$BIN" overlay-delete "$stage" new.txt
publish=("$BIN" overlay-publish "$stage" --message staged --request-id first)
refused 'publish only a removed new file' 'no effective staged changes' "${publish[@]}"
mkdir -m 700 "$stage/records/p-zz"
refused 'publish with an unknown record folder' 'invalid staged record directory' "${publish[@]}"
rmdir "$stage/records/p-zz"
"$BIN" overlay-put "$stage" f.txt "$same"
refused 'publish the bytes of the base' 'Staged changes produce the original tree' "${publish[@]}"

# A second put keeps the executable bit. Header bytes: file, executable.
"$BIN" overlay-put "$stage" f.txt "$new" --executable true
"$BIN" overlay-put "$stage" f.txt "$new"
equal 'the executable bit after a second put' "$(head -c 2 "$record/entry" | od -An -tx1 | tr -d ' \n')" 0101
# The folder "sub" has one file. Without it the folder is gone from the commit.
"$BIN" overlay-delete "$stage" sub/n.txt
accepted 'publish' "${publish[@]}"
field_is 'publish' status published
head=$(json_field head)
observe 'ref-state' "$BIN" ref-state keep
field_is 'ref-state' head "$head"
equal 'the published files' "$(files_of keep)" f.txt
accepted 'the published file' "$BIN" file show --ignore-working-copy -r keep f.txt
equal 'the published file' "$observed_out" staged

# A request ID of the last publication is not accepted for other edits.
stage="$WORKROOT/stage-2"
"$BIN" overlay-init "$head" "$stage" --bookmark keep
"$BIN" overlay-put "$stage" f.txt "$same"
watched=("$PWD/.jj/repo" "$stage")
refused 'publish with a used request ID' 'Request ID already used' \
    "$BIN" overlay-publish "$stage" --message again --request-id first
accepted 'publish with a new request ID' "$BIN" overlay-publish "$stage" --message again --request-id second
field_is 'publish with a new request ID' status published

finish_checked commands
