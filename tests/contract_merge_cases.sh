#!/usr/bin/env bash
# The five upstream merge cases on SliceBackend, on store formats 1, 4, 5 and 6.
# This script observes: it fails when its setup fails, not because of what it sees.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"

# setup NAME FORMAT: a new repository of that store format. Leaves the shell in it.
setup() {
    dir="$WORKROOT/$1"
    local flags=()
    mkdir -p "$dir/repo"
    case $2 in
        v4) flags=(--packed-trees) ;;
        v5) flags=(--pool "$dir/pool") ;;
        v6) flags=(--pool "$dir/pool" --packed-trees) ;;
    esac
    if [[ $2 == v5 || $2 == v6 ]]; then "$BIN" pool-init "$dir/pool"; fi
    cd "$dir/repo"
    "$BIN" init-slice "${flags[@]}"
    grep -qx "version=${2#v}" .jj/repo/store/slicevcs-format
}
commit_base() {
    "$BIN" commit -m base
    BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
}
# side COMMAND...: a commit above the base with that change. Sets side_id.
side() {
    "$BIN" new "$BASE"
    "$@"
    side_id=$("$BIN" log -r @ --no-graph -T commit_id)
}
# merge KEY A B: merge the two sides and save conflict or clean, and the files.
merge() {
    run "$1.new" "$BIN" new "$2" "$3"
    [[ $("$BIN" log -r '@-' --no-graph -T '"x"') == xx ]]
    conflict_result "$1.merge" @
    files_result "$1.files" @
}

# Case 1: both sides edit separate lines of a file with NUL bytes.
bin_file() { printf '%s\000\nkeep 1\nkeep 2\nkeep 3\n%s\000\n' "$1" "$2" > "$3"; }
binary_case() {
    local key="$1.binary" word=other
    setup "$key" "$1"
    bin_file first last bin.dat
    commit_base
    side bin_file 'first A' last bin.dat
    A=$side_id
    side bin_file first 'last B' bin.dat
    B=$side_id
    # Control: the fixture has NUL bytes, and each side differs from the base.
    [[ $(tr -dc '\000' < bin.dat | wc -c) -eq 2 ]]
    bin_file first last "$dir/base.bin"
    bin_file 'first A' last "$dir/a.bin"
    bin_file first 'last B' "$dir/b.bin"
    bin_file 'first A' 'last B' "$dir/both.bin"
    "$BIN" file show -r "$A" bin.dat | cmp - "$dir/a.bin"
    "$BIN" file show -r "$B" bin.dat | cmp - "$dir/b.bin"

    merge "$key" "$A" "$B"
    "$BIN" file show -r @ bin.dat > "$dir/merged.bin"
    observe "$key: merged bytes" od -c "$dir/merged.bin"
    for name in both a b base; do
        if cmp -s "$dir/merged.bin" "$dir/$name.bin"; then word=$name; fi
    done
    result "$key.edits_in_file" "$word"
}

# Cases 2 to 4: A renames x to y. B deletes, renames or edits x.
x_file() { printf 'line 1\nline 2\nline 3\n' > x; }
edit_x() { printf 'line 1\nline 2 edited\nline 3\n' > x; }
rename_case() {
    local key="$1.$2" expected word other
    setup "$key" "$1"
    x_file
    printf 'keep\n' > keep
    commit_base
    side mv x y
    A=$side_id
    case $2 in
        rename_delete) side rm x; expected=keep ;;
        rename_rename) side mv x z; expected=keep,z ;;
        rename_edit) side edit_x; expected=keep,x ;;
    esac
    B=$side_id
    # Control: each side holds the change that the case names.
    [[ $(files_of "$A") == keep,y && $(files_of "$B") == "$expected" ]]

    merge "$key" "$A" "$B"
    for file in x y z; do
        word=absent
        observe "$key: $file" "$BIN" file show -r @ "$file"
        if [[ $observed_rc == 0 ]]; then
            other=$(printf 'line 1\nline 2\nline 3')
            case "$observed_out" in
                "$other") word=base ;;
                *'<<<<<<<'*) word=markers ;;
                *) word=other ;;
            esac
        fi
        result "$key.content_$file" "$word"
    done
}

# Case 5: describe a commit that has a bookmark, with no remotes.
describe_case() {
    local key="$1.describe" word=other
    setup "$key" "$1"
    printf 'base\n' > f.txt
    commit_base
    "$BIN" bookmark create main -r "$BASE"
    # Control: the bookmark names the commit that is about to be described.
    [[ $("$BIN" log -r main --no-graph -T commit_id) == "$BASE" ]]
    run "$key.command" "$BIN" describe -r main -m rewritten
    observe "$key: bookmark" "$BIN" log --ignore-working-copy -r main --no-graph -T 'commit_id ++ " " ++ description.first_line()'
    case "$observed_out" in
        "$BASE base") word=stayed ;;
        *' rewritten') word=moved ;;
    esac
    result "$key.bookmark" "$word"
    observe "$key: old commit" "$BIN" log --ignore-working-copy -r "$BASE" --no-graph -T 'if(hidden, "hidden", "visible")'
    word=other
    case "$observed_out" in
        hidden | visible) word=$observed_out ;;
    esac
    result "$key.old_commit" "$word"
}

for format in v1 v4 v5 v6; do
    binary_case "$format"
    for case_name in rename_delete rename_rename rename_edit; do
        rename_case "$format" "$case_name"
    done
    describe_case "$format"
done
finish merge_cases
