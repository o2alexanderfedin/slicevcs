#!/usr/bin/env bash
# A store or state file with an unknown version is refused through the command
# line, and nothing changes. Store formats 1, 4, 5 and 6. No mount is needed.
# This script asserts: it prints no RESULT lines. "REFUSED input format=N" means
# that both tries of each command for that input failed with the expected text,
# and that the checked folders and the changed file stayed equal.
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

failures=0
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
    outside_manifest > "$WORKROOT/outside.now"
    if ! cmp -s "$WORKROOT/outside.changed" "$WORKROOT/outside.now"; then
        echo "OUTSIDE_STORE_CHANGED $label"
        diff "$WORKROOT/outside.changed" "$WORKROOT/outside.now" | sed 's/^/  /' || true
    fi
    # cp onto an existing file keeps its mode; -p restores a removed one.
    if [[ -e $file ]]; then cp -- "$original" "$file"; else cp -p -- "$original" "$file"; fi
    manifest "${folders[@]}" > "$WORKROOT/now"
    cmp -s "$WORKROOT/before" "$WORKROOT/now" || fail 'the folders differ after the original is back'
    controls
    if [[ $failures == "$failed_before" ]]; then printf 'REFUSED %s\n' "$label"; fi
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
    commands=('log --ignore-working-copy' status)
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

if [[ $failures != 0 ]]; then
    echo "$failures checks failed"
    exit 1
fi
finish refusal
