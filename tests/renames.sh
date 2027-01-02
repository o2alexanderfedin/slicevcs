#!/usr/bin/env bash
# Exact renames and merges through the real command, for plain and packed stores.
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then extra+=(--packed-trees); fi
root="$WORKROOT/renames-${PACKED_TREES:-0}"
mkdir "$root"
# changes ARGUMENTS...: the change lines of the command, sorted.
changes() {
    printf -- '--- %s\n' "$*" >&2
    "$BIN" "$@" > "$root/out.txt"
    cat "$root/out.txt" >&2
    sed -n '/^[A-Z] /p' "$root/out.txt" | LC_ALL=C sort
}
# shows EXPECTED ARGUMENTS...: the change lines are the lines of EXPECTED.
shows() {
    local expected=$1
    shift
    changes "$@" | diff <(LC_ALL=C sort "$expected") -
}
# repo NAME: a new repository, as the current directory.
repo() {
    mkdir "$root/$1"
    cd "$root/$1"
    "$BIN" init-slice "${extra[@]}"
}
id() { "$BIN" log --no-graph -r "$1" -T commit_id; }
# merge_shows EXPECTED: `@` is a merge. Each command shows the same lines.
merge_shows() {
    shows "$1" status
    shows "$1" diff --summary -r @
    shows "$1" log --summary --no-graph -r @
    shows "$1" show --summary @
}

mkdir "$root/repo"
cd "$root/repo"
"$BIN" init-slice "${extra[@]}"
mkdir p
printf 'moved\n' > old.txt
printf 'mode\n' > tool.sh
ln -s old-target link
: > empty
printf 'shared\n' > p/name
"$BIN" commit -m base
mv old.txt new.txt
mv tool.sh run.sh
chmod +x run.sh
mv link link-moved
mv empty empty-moved
mkdir a z
cp p/name a/other
cp p/name z/name
rm p/name
rmdir p
# Same content under two new names: the first path in byte order is the rename.
printf '%s\n' 'R {old.txt => new.txt}' 'R {tool.sh => run.sh}' 'R {link => link-moved}' \
    'D empty' 'A empty-moved' 'R {p/name => a/other}' 'A z/name' > "$root/renames.expected"
shows "$root/renames.expected" status
shows "$root/renames.expected" diff --summary
"$BIN" diff --git > "$root/git.txt"
cat "$root/git.txt"
for line in 'rename from old.txt' 'rename to new.txt' 'rename from p/name' 'rename to a/other' \
    'rename from link' 'rename to link-moved' 'rename from tool.sh' 'rename to run.sh' \
    'old mode 100644' 'new mode 100755'; do
    grep -qxF -- "$line" "$root/git.txt"
done
"$BIN" commit -m renames
shows "$root/renames.expected" log --summary --no-graph -r @-
shows "$root/renames.expected" show --summary @-
echo "RENAMES_PASS packed=${PACKED_TREES:-0}"
# The parents hold the same bytes under different names: every removed path is shown.
repo equal
printf 'base\n' > base
"$BIN" commit -m base
BASE=$(id @-)
printf 'same\n' > x
"$BIN" commit -m left
A=$(id @-)
"$BIN" new "$BASE"
printf 'same\n' > y
"$BIN" commit -m right
B=$(id @-)
"$BIN" new "$A" "$B"
rm x y
printf 'same\n' > z
printf '%s\n' 'D x' 'D y' 'A z' > "$root/equal.expected"
merge_shows "$root/equal.expected"
# Both parents hold `f`, so its move is one rename.
repo common
printf 'same\n' > f
"$BIN" commit -m base
BASE=$(id @-)
printf 'a\n' > a
"$BIN" commit -m left
A=$(id @-)
"$BIN" new "$BASE"
printf 'b\n' > b
"$BIN" commit -m right
B=$(id @-)
"$BIN" new "$A" "$B"
mv f g
printf '%s\n' 'R {f => g}' > "$root/common.expected"
merge_shows "$root/common.expected"
# Three parents: all hold `f`, and only the first holds `h`.
repo three
printf 'same\n' > f
"$BIN" commit -m base
BASE=$(id @-)
printf 'only in one\n' > h
"$BIN" commit -m one
A=$(id @-)
"$BIN" new "$BASE"
printf 'b\n' > b
"$BIN" commit -m two
B=$(id @-)
"$BIN" new "$BASE"
printf 'c\n' > c
"$BIN" commit -m three
C=$(id @-)
"$BIN" new "$A" "$B" "$C"
test "$("$BIN" log --no-graph -r @ -T 'parents.len()')" = 3
mv f g
mv h i
printf '%s\n' 'R {f => g}' 'D h' 'A i' > "$root/three.expected"
merge_shows "$root/three.expected"
# A merged branch that moved a file: the range compares the parent and the merge.
repo branch
printf 'same\n' > x
"$BIN" commit -m parent
P1=$(id @-)
mv x y
"$BIN" commit -m move
P2=$(id @-)
"$BIN" new "$P1" "$P2"
"$BIN" commit -m merge
M=$(id @-)
test "$("$BIN" log --no-graph -r "$M" -T 'parents.len()')" = 2
printf '%s\n' 'R {x => y}' > "$root/branch.expected"
printf '%s\n' 'R {y => x}' > "$root/branch-back.expected"
shows "$root/branch.expected" diff --summary -r "$P1..$M"
shows "$root/branch.expected" diff --summary --from "$P1" --to "$M"
shows "$root/branch-back.expected" diff --summary --from "$M" --to "$P1"
cd "$root/common"
# A path argument: the old name shows the removal, the new name the rename.
printf '%s\n' 'D f' > "$root/old.expected"
shows "$root/old.expected" status f
shows "$root/common.expected" status g
# Two heads that moved the same file to different names.
repo heads
printf 'same\n' > x
"$BIN" commit -m base
BASE=$(id @-)
mv x g1
"$BIN" commit -m one
H1=$(id @-)
"$BIN" new "$BASE"
mv x g2
"$BIN" commit -m two
H2=$(id @-)
printf '%s\n' 'D x' 'A g1' 'A g2' > "$root/heads.expected"
shows "$root/heads.expected" diff --summary -r "$H1|$H2"
# Two roots with unrelated parents, which hold the same bytes under two names.
repo roots
"$BIN" new 'root()'
printf 'same\n' > x
"$BIN" commit -m x
P1=$(id @-)
printf 'c1\n' > c1
"$BIN" commit -m c1
C1=$(id @-)
"$BIN" new 'root()'
printf 'same\n' > y
"$BIN" commit -m y
P2=$(id @-)
printf 'c2\n' > c2
"$BIN" commit -m c2
C2=$(id @-)
test "$P1" != "$P2"
"$BIN" new "$C1" "$C2"
rm x y
printf 'same\n' > z
printf '%s\n' 'A c1' 'A c2' 'D x' 'D y' 'A z' > "$root/roots.expected"
shows "$root/roots.expected" diff --summary -r "$C1|$C2|@"
# A conflicted commit shows an add and a removal.
repo conflict
printf 'base\n' > c
printf 'same\n' > m
"$BIN" commit -m base
BASE=$(id @-)
printf 'left\n' > c
"$BIN" commit -m left
A=$(id @-)
"$BIN" new "$BASE"
printf 'right\n' > c
"$BIN" commit -m right
B=$(id @-)
"$BIN" new "$A" "$B"
test "$("$BIN" log --no-graph -r @ -T 'if(conflict, "conflict", "clean")')" = conflict
mv m n
printf '%s\n' 'D m' 'A n' > "$root/conflict.expected"
shows "$root/conflict.expected" status
echo "MERGE_RENAMES_PASS packed=${PACKED_TREES:-0}"
