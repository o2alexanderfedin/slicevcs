#!/usr/bin/env bash
# A store or state file with an unknown version is refused through the command
# line, and nothing changes. Store files on formats 1, 4, 5 and 6; then
# workspace, overlay, import and receipt state. No mount is needed.
# This script asserts: it prints no RESULT lines. "REFUSED input format=N" means
# that both tries of each command for that input failed with the expected text,
# and that the checked folders and the changed file stayed equal.
# "IGNORED" is for an input that the product does not refuse.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"

# manifest DIR...: type, mode, path, link target and file hash of each entry.
manifest() {
    local dir
    for dir in "$@"; do
        printf 'ROOT %s\n' "${dir#"$WORKROOT"/}"
        (cd "$dir" && find . -printf '%y %m %p %l\n' | LC_ALL=C sort &&
            find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum)
    done
}
# The same for the .jj folders, without the store. Changes here are reported,
# but they do not fail the script.
outside_manifest() {
    local dir
    for dir in "${metadata[@]}"; do
        printf 'ROOT %s\n' "${dir#"$WORKROOT"/}"
        (cd "$dir" && find . -path ./repo/store -prune -o -printf '%y %m %p %l\n' | LC_ALL=C sort &&
            find . -path ./repo/store -prune -o -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum)
    done
}

# The comparison must be able to fail. Show it for each kind of change.
probe="$WORKROOT/probe"
for change in none same content mode link folder; do
    rm -rf "$probe"
    mkdir -p "$probe"
    printf 'a\n' > "$probe/file"
    ln -s file "$probe/link"
    case $change in
        content) printf 'b\n' > "$probe/file" ;;
        mode) chmod 700 "$probe/file" ;;
        link) ln -sfn other "$probe/link" ;;
        folder) mkdir "$probe/empty" ;;
    esac
    manifest "$probe" > "$WORKROOT/probe.$change"
    if [[ $change == none ]]; then continue; fi
    if [[ $change == same ]]; then
        cmp "$WORKROOT/probe.none" "$WORKROOT/probe.same"
    elif cmp -s "$WORKROOT/probe.none" "$WORKROOT/probe.$change"; then
        echo "FATAL: the comparison missed a changed $change"
        exit 1
    else
        echo "The comparison notices a changed $change."
    fi
done

failures=0 refused=0
fail() {
    printf 'FINDING %s: %s\n' "$label" "$*"
    failures=$((failures + 1))
}
# unchanged WHEN: the checked folders still equal the manifest of the input.
unchanged() {
    manifest "${folders[@]}" > "$WORKROOT/now"
    if ! cmp -s "$WORKROOT/changed" "$WORKROOT/now"; then
        fail "$1 changed the checked folders"
        diff "$WORKROOT/changed" "$WORKROOT/now" | sed 's/^/  /' || true
    fi
}
# report_outside: show a change under .jj, outside the store.
report_outside() {
    outside_manifest > "$WORKROOT/outside.now"
    if ! cmp -s "$WORKROOT/outside.changed" "$WORKROOT/outside.now"; then
        echo "OUTSIDE_STORE_CHANGED $label"
        diff "$WORKROOT/outside.changed" "$WORKROOT/outside.now" | sed 's/^/  /' || true
    fi
}
# Every command works on the good state. Without this a refusal proves nothing.
controls() {
    local command argv
    for command in "${commands[@]}"; do
        read -ra argv <<< "$command"
        observe "$label control: $command" "$BIN" "${argv[@]}"
        if [[ $observed_rc != 0 ]]; then
            echo "FATAL $label: the good state does not work: $command"
            exit 1
        fi
    done
    if [[ -n $output ]]; then rm -rf -- "$output"; fi
}

# refuse INPUT TEXT FILE CHANGE...: run CHANGE, which edits or removes FILE,
# require two refusals of each command with TEXT, and put FILE back.
# Uses format, commands, folders, metadata and output (a path that a refused
# command must not create, or empty).
refuse() {
    local input=$1 text=$2 file=$3
    shift 3
    local label="$input format=$format" failed_before=$failures command argv try
    local original="$WORKROOT/original" altered="$WORKROOT/altered"
    rm -f "$original" "$altered"
    controls
    manifest "${folders[@]}" > "$WORKROOT/before"
    cp -p -- "$file" "$original"
    "$@"
    if [[ -e $file ]]; then cp -p -- "$file" "$altered"; fi
    manifest "${folders[@]}" > "$WORKROOT/changed"
    outside_manifest > "$WORKROOT/outside.changed"
    if cmp -s "$WORKROOT/before" "$WORKROOT/changed"; then
        echo "FATAL $label: the comparison does not see the change"
        exit 1
    fi
    for try in 1 2; do
        for command in "${commands[@]}"; do
            read -ra argv <<< "$command"
            observe "$label try $try: $command" "$BIN" "${argv[@]}"
            if [[ $observed_rc == 0 || $observed_out != *"$text"* ]]; then
                fail "try $try of '$command' did not refuse with: $text"
            fi
            unchanged "try $try of '$command'"
            if [[ -e $altered ]]; then
                cmp -- "$altered" "$file" || fail "try $try of '$command' changed the input file"
            elif [[ -e $file || -L $file ]]; then
                fail "try $try of '$command' created the missing file"
            fi
            if [[ -n $output && -e $output ]]; then
                fail "try $try of '$command' created its destination"
                rm -rf -- "$output"
            fi
        done
    done
    report_outside
    # cp onto an existing file keeps its mode; -p restores a removed one.
    if [[ -e $file ]]; then cp -- "$original" "$file"; else cp -p -- "$original" "$file"; fi
    manifest "${folders[@]}" > "$WORKROOT/now"
    cmp -s "$WORKROOT/before" "$WORKROOT/now" || fail 'the folders differ after the original is back'
    controls
    report_refused
}
# report_refused: uses label and failed_before.
report_refused() {
    if [[ $failures == "$failed_before" ]]; then
        printf 'REFUSED %s\n' "$label"
        refused=$((refused + 1))
    fi
}

# The changes.
put() { printf '%s' "$2" > "$1"; }
append_line() { printf 'extra=1\n' >> "$1"; }
next_version() { sed -i 's/"version":1,/"version":2,/' "$1"; }
# The arena magic ends in V2. Write V3 at the same offset, with the same length.
arena_v3() {
    [[ $(dd if="$1" bs=1 skip="$2" count=1 status=none) == 2 ]]
    printf '3' | dd of="$1" bs=1 seek="$2" conv=notrunc status=none
}
record_header_two() { printf '\002\000' | dd of="$1" bs=1 conv=notrunc status=none; }
next_schema() { sed -i 's/^{"schema":1,/{"schema":2,/' "$1"; }

# new_repository NAME FORMAT: one commit with f.txt. Sets dir, repo, store and
# format, and leaves the shell in the repository.
new_repository() {
    dir="$WORKROOT/$1" format=$2
    repo="$dir/repo"
    store="$repo/.jj/repo/store"
    local flags=()
    mkdir -p "$repo"
    if [[ $format == [56] ]]; then
        "$BIN" pool-init "$dir/pool"
        flags=(--pool "$dir/pool")
    fi
    if [[ $format == [46] ]]; then flags+=(--packed-trees); fi
    cd "$repo"
    "$BIN" init-slice "${flags[@]}"
    grep -qx "version=$format" "$store/slicevcs-format"
    printf 'base\n' > f.txt
    "$BIN" commit -m base
    BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
}

# The store, pool and tree files, on all four formats.
for number in 1 4 5 6; do
    new_repository "format$number" "$number"
    commands=('log --ignore-working-copy --no-graph -T commit_id' status)
    folders=("$store")
    if [[ $format == [56] ]]; then folders+=("$dir/pool"); fi
    metadata=("$repo/.jj")
    output=''
    marker="$store/slicevcs-format"
    for version in 0 2 3 7; do
        refuse "marker_version_$version" 'unsupported SliceVCS store format' "$marker" \
            sed -i "s/^version=$format\$/version=$version/" "$marker"
    done
    refuse marker_empty 'unsupported SliceVCS store format' "$marker" truncate -s 0 "$marker"
    refuse marker_extra_line 'unsupported SliceVCS store format' "$marker" append_line "$marker"
    refuse marker_missing 'missing SliceVCS format marker' "$marker" rm -- "$marker"
    refuse store_type 'Unsupported commit backend type' "$store/type" put "$store/type" future-store
    if [[ $format == [56] ]]; then
        members=("$dir/pool/members"/*)
        [[ ${#members[@]} == 1 && -f ${members[0]} ]]
        refuse pool_marker 'unsupported pool marker' "$dir/pool/slicevcs-pool" \
            next_version "$dir/pool/slicevcs-pool"
        refuse pool_link 'invalid or relocated pool member' "$store/slicevcs-pool-link" \
            next_version "$store/slicevcs-pool-link"
        refuse pool_member 'repository member binding mismatch' "${members[0]}" \
            next_version "${members[0]}"
    fi
    if [[ $format == [46] ]]; then
        refuse tree_index_magic 'unknown tree arena file format' "$store/packed-tree-index" \
            arena_v3 "$store/packed-tree-index" 23
        refuse tree_data_magic 'unknown tree arena file format' "$store/packed-tree-data" \
            arena_v3 "$store/packed-tree-data" 22
    fi
done

# Projected workspace state. It is outside the store, so the folder that holds
# it is checked too. Both commands load the workspace and make no snapshot.
new_repository projected 1
proj="$dir/proj" working="$dir/proj/.jj/working_copy" state="$dir/proj/.jj/working_copy/projection.json"
"$BIN" project-add "$proj" --name writer --writable
cd "$proj"
"$BIN" new "$BASE"
[[ $(cat "$working/type") == slice-projected-writable-v1 ]]
[[ $("$BIN" project-read f.txt) == base ]]
commands=(project-overlay-status 'project-read f.txt')
folders=("$store" "$working")
metadata=("$repo/.jj" "$proj/.jj")
output=''
refuse workspace_type 'Unsupported working copy backend type' "$working/type" \
    put "$working/type" future-working-copy
refuse projection_version 'invalid projection state' "$state" \
    sed -i 's/"version":2,/"version":3,/' "$state"
refuse projection_field 'unknown field' "$state" sed -i 's/^{/{"future":1,/' "$state"
refuse projection_mode 'projection mode/state version mismatch' "$state" \
    sed -i 's/"version":2,/"version":1,/' "$state"

# An overlay on a pooled store with one staged file.
new_repository overlay 5
stage="$dir/stage"
"$BIN" bookmark create keep -r "$BASE"
"$BIN" overlay-init "$BASE" "$stage" --bookmark keep
printf 'staged\n' > "$dir/new.txt"
"$BIN" overlay-put "$stage" f.txt "$dir/new.txt"
[[ $("$BIN" overlay-read "$stage" f.txt) == staged ]]
entries=$(find "$stage/records" -type f -name entry)
[[ -f $entries ]]
commands=("overlay-read $stage f.txt")
folders=("$store" "$dir/pool" "$stage")
metadata=("$repo/.jj")
refuse overlay_version 'invalid or relocated overlay' "$stage/overlay.json" \
    next_version "$stage/overlay.json"
refuse overlay_record 'invalid overlay record header' "$entries" record_header_two "$entries"

# The import manifest of a small synthetic Git repository.
format=1
dir="$WORKROOT/import"
mkdir -p "$dir"
cd "$dir"
(
    export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
    export GIT_AUTHOR_NAME=SliceVCS-Test GIT_AUTHOR_EMAIL=slicevcs-test@example.invalid
    export GIT_COMMITTER_NAME=SliceVCS-Test GIT_COMMITTER_EMAIL=slicevcs-test@example.invalid
    git init -q -b main source
    printf 'base\n' > source/f.txt
    git -C source add f.txt
    git -C source commit -qm base
    git clone --mirror --quiet source mirror.git
)
"$BIN" import-git mirror.git imported
cd imported
store="$dir/imported/.jj/repo/store"
grep -qx "version=$format" "$store/slicevcs-format"
output="$dir/export.git"
commands=('verify-git-import ../mirror.git' "export-git $output --imported-history-only")
folders=("$store")
metadata=("$dir/imported/.jj")
manifest_file="$store/git-import-v1/manifest.json"
refuse import_schema 'unknown import manifest version' "$manifest_file" next_schema "$manifest_file"

# An unknown mirror outbox stops sync before the Git mirror changes. The bookmark
# has moved, so a sync that reads the outbox too late would move the Git ref.
new_repository mirror 1
label="mirror_outbox format=$format"
failed_before=$failures
mirror="$dir/mirror.git"
"$BIN" bookmark create main -r "$BASE"
"$BIN" mirror configure "$mirror" --bookmark main --mode full
"$BIN" mirror enable
"$BIN" mirror sync
printf 'next\n' > f.txt
"$BIN" commit -m next
"$BIN" bookmark set main -r '@-'
old_ref=$(git --git-dir="$mirror" rev-parse main)
file="$repo/.jj/repo/git-mirror-outbox-v1.json"
folders=("$store" "$mirror")
cp -p -- "$file" "$WORKROOT/original"
sed -i 's/"schema": *1,/"schema":2,/' "$file"
if cmp -s "$WORKROOT/original" "$file"; then
    echo "FATAL $label: the outbox was not changed"
    exit 1
fi
cp -p -- "$file" "$WORKROOT/altered"
manifest "${folders[@]}" > "$WORKROOT/changed"
for try in 1 2; do
    observe "$label try $try: mirror sync" "$BIN" mirror sync
    if [[ $observed_rc == 0 || $observed_out != *'invalid mirror outbox record'* ]]; then
        fail "try $try did not refuse with: invalid mirror outbox record"
    fi
    unchanged "try $try"
    cmp -- "$WORKROOT/altered" "$file" || fail "try $try changed the outbox"
done
cp -- "$WORKROOT/original" "$file"
"$BIN" mirror sync
if [[ $(git --git-dir="$mirror" rev-parse main) == "$old_ref" ]]; then
    echo "FATAL $label: sync with the original outbox did not move the Git ref"
    exit 1
fi
report_refused

# A publication receipt with an unknown name is ignored today, not refused: a
# repeated request is no longer recognized. The pinned Jujutsu does not check a
# hash when it reads an operation file.
new_repository receipt 1
label="receipt_name format=$format"
failed_before=$failures
observe "$label: ref-state" "$BIN" ref-state release
publish=("$BIN" publish-ref release --expected-operation "$(json_field operation)"
    --expected-head absent --target "$BASE" --request-id r1)
# published STATUS: the request succeeds with that status.
published() {
    observe "$label: expect $1" "${publish[@]}"
    if [[ $observed_rc != 0 || $(json_field status) != "$1" ]]; then
        echo "FATAL $label: the request did not give $1"
        exit 1
    fi
}
published published
operation=$(json_field operation)
published already_published
operations="$repo/.jj/repo/op_store/operations"
heads="$repo/.jj/repo/op_heads/heads"
file="$operations/$operation"
[[ -f $file && -f $heads/$operation ]]
folders=("$store" "$operations" "$heads")
metadata=("$repo/.jj")
manifest "${folders[@]}" > "$WORKROOT/before"
cp -p -- "$file" "$WORKROOT/original"
python3 -I -c '
import sys
path = sys.argv[1]
old, new = b"slicevcs.ref-publication.v1", b"slicevcs.ref-publication.v2"
data = open(path, "rb").read()
assert data.count(old) == 1
open(path, "wb").write(data.replace(old, new))
' "$file"
cp -p -- "$file" "$WORKROOT/altered"
manifest "${folders[@]}" > "$WORKROOT/changed"
outside_manifest > "$WORKROOT/outside.changed"
if cmp -s "$WORKROOT/before" "$WORKROOT/changed"; then
    echo "FATAL $label: the comparison does not see the change"
    exit 1
fi
for try in 1 2; do
    observe "$label try $try" "${publish[@]}"
    if [[ $observed_rc == 0 || $observed_out != *'Stale publication operation'* ]]; then
        fail "try $try did not end with: Stale publication operation"
    fi
    unchanged "try $try"
    cmp -- "$WORKROOT/altered" "$file" || fail "try $try changed the operation file"
done
report_outside
cp -- "$WORKROOT/original" "$file"
manifest "${folders[@]}" > "$WORKROOT/now"
cmp -s "$WORKROOT/before" "$WORKROOT/now" || fail 'the folders differ after the original is back'
published already_published
if [[ $failures == "$failed_before" ]]; then printf 'IGNORED %s\n' "$label"; fi

# A removed or skipped input must not pass unseen.
if [[ $refused != 50 ]]; then fail "$refused inputs were refused, not 50"; fi
if [[ $failures != 0 ]]; then
    echo "$failures checks failed"
    exit 1
fi
finish refusal
