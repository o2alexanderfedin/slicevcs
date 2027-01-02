#!/usr/bin/env bash
# The commits that `log PATH` lists, for plain and packed stores.
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then extra+=(--packed-trees); fi
root="$WORKROOT/path-history-${PACKED_TREES:-0}"
mkdir "$root"
failed=()
# repo NAME: a new repository, as the current directory.
repo() {
    mkdir "$root/$1"
    cd "$root/$1"
    "$BIN" init-slice "${extra[@]}"
}
id() { "$BIN" log --no-graph -r "$1" -T commit_id; }
save() { "$BIN" commit -m "$1"; }
# same CASE ARGUMENTS...: `log ARGUMENTS`, with the description of each commit
# as its first line, prints exactly the lines of stdin.
same() {
    local name=$1
    shift
    cat > "$root/expected"
    "$BIN" log --no-graph -T 'description.first_line() ++ "\n"' "$@" > "$root/observed"
    echo "PATH_HISTORY case=$name log $* -> $(paste -sd'|' "$root/observed")"
    if ! diff "$root/expected" "$root/observed"; then failed+=("$name"); fi
}
# lists CASE PATH: `log PATH` and `log -r 'files("PATH")'` print the lines of stdin.
lists() {
    local expected
    expected=$(cat)
    same "$1" "$2" <<< "$expected"
    same "$1-files" -r "files(\"$2\")" <<< "$expected"
}

repo edits
mkdir -p dir/sub
printf 'text 1\n' > text.txt
printf 'binary\0one\n' > data.bin
printf 'tool\n' > tool.sh
printf 'gone\n' > gone.txt
printf 'other 1\n' > other.txt
printf 'a 1\n' > dir/a
printf 'b 1\n' > dir/sub/b
save 'add all'
printf 'text 2\n' > text.txt
save 'edit text'
printf 'binary\0two\n' > data.bin
save 'edit binary'
chmod +x tool.sh
save 'change mode'
printf 'other 2\n' > other.txt
save 'change other file'
save 'empty commit'
test "$("$BIN" log --no-graph -r @- -T 'if(empty, "empty", "changed")')" = empty
printf 'a 2\n' > dir/a
save 'edit dir a'
printf 'c 1\n' > dir/c
save 'add dir c'
printf 'b 2\n' > dir/sub/b
save 'edit nested file'
rm dir/a
save 'remove dir a'
rm gone.txt
save 'remove gone'
test ! -e gone.txt
lists text-file text.txt <<'EOF'
edit text
add all
EOF
lists binary-file data.bin <<'EOF'
edit binary
add all
EOF
lists executable-bit tool.sh <<'EOF'
change mode
add all
EOF
lists removed-file gone.txt <<'EOF'
remove gone
add all
EOF
lists folder dir <<'EOF'
remove dir a
edit nested file
add dir c
edit dir a
add all
EOF

# A rename is not followed.
repo rename
printf 'moved 1\n' > old.txt
printf 'x 1\n' > x
save 'add old'
printf 'moved 2\n' > old.txt
save 'edit old'
mv old.txt new.txt
save 'rename'
printf 'moved 3\n' > new.txt
save 'edit new'
printf 'x 2\n' > x
save 'change other file'
lists rename-old old.txt <<'EOF'
rename
edit old
add old
EOF
lists rename-new new.txt <<'EOF'
edit new
rename
EOF
same rename-summary --summary new.txt <<'EOF'
edit new
M new.txt
rename
R {old.txt => new.txt}
EOF

# A merge is listed only if it differs from its joined parents.
repo merge
printf 'f base\n' > f
printf 'g base\n' > g
save 'base'
base=$(id @-)
printf 'f left\n' > f
save 'left'
left=$(id @-)
"$BIN" new "$base"
printf 'g right\n' > g
save 'right'
right=$(id @-)
"$BIN" new "$left" "$right"
# `f` of this merge differs from `f` of the right parent.
save 'join only'
test "$("$BIN" log --no-graph -r @- -T 'parents.len()')" = 2
lists merge-that-joins f <<'EOF'
left
base
EOF
"$BIN" new "$left" "$right"
printf 'f merged\n' > f
save 'merge with own change'
test "$("$BIN" log --no-graph -r @- -T 'parents.len()')" = 2
lists merge-with-change f <<'EOF'
merge with own change
left
base
EOF

# A rebase brings a commit into a conflict on the path.
repo rebase
printf 'base\n' > f
save 'base'
base=$(id @-)
printf 'theirs\n' > f
save 'theirs'
theirs=$(id @-)
"$BIN" new "$base"
printf 'ours\n' > f
save 'ours'
ours=$("$BIN" log --no-graph -r @- -T change_id)
"$BIN" rebase -r "$ours" -d "$theirs"
test "$("$BIN" log --no-graph -r "$ours" -T 'if(conflict, "conflict", "clean")')" = conflict
lists rebase-conflict f <<'EOF'
ours
theirs
base
EOF

if [[ ${#failed[@]} != 0 ]]; then
    printf 'PATH_HISTORY_FAILED %s\n' "${failed[@]}"
    exit 1
fi
echo "PATH_HISTORY_PASS packed=${PACKED_TREES:-0}"
