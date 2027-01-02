#!/usr/bin/env bash
# Qualification fixture for both legacy and packed native stores.
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then extra+=(--packed-trees); fi
root="$WORKROOT/writable-${PACKED_TREES:-0}"
mkdir "$root"
mkdir "$root/repo"
cd "$root/repo"
"$BIN" init-slice "${extra[@]}"
mkdir -p docs
printf 'base\n' > base.txt
printf 'keep\n' > docs/keep
printf 'remove\n' > gone.txt
ln -s docs alias
"$BIN" commit -m base
BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" project-add "$root/read-only" --name read-only
"$BIN" project-add "$root/projected" --name writer --writable
printf 'edited\n' > "$root/input-a"
printf 'second\n' > "$root/input-b"
printf '#!/bin/sh\nprintf "hello\\n"\n' > "$root/input-exec"
(cd "$root/read-only"; if "$BIN" project-write new.txt "$root/input-a"; then exit 1; fi)
cd "$root/projected"
"$BIN" new "$BASE"
test "$(cat .jj/working_copy/type)" = slice-projected-writable-v1
"$BIN" project-read base.txt > "$root/original"
cmp "$root/repo/base.txt" "$root/original"
"$BIN" project-overlay-status > "$root/pre.json"
# Capture published operation state before local staging.
find "$root/repo/.jj/repo/op_heads" -type f -print | sort > "$root/op.before"
"$BIN" project-write base.txt "$root/input-a" --replace
"$BIN" project-write fresh/new.bin "$root/input-b"
"$BIN" project-remove gone.txt
"$BIN" project-write run.sh "$root/input-exec" --executable
"$BIN" project-write one.bin "$root/input-a" &
p1=$!
"$BIN" project-write two.bin "$root/input-b" &
p2=$!
wait "$p1"
wait "$p2"
"$BIN" project-read base.txt > "$root/actual"
cmp "$root/input-a" "$root/actual"
"$BIN" project-read fresh/new.bin > "$root/actual"
cmp "$root/input-b" "$root/actual"
"$BIN" project-read one.bin > "$root/actual"
cmp "$root/input-a" "$root/actual"
"$BIN" project-read two.bin > "$root/actual"
cmp "$root/input-b" "$root/actual"
if "$BIN" project-read gone.txt > /dev/null; then exit 1; fi
"$BIN" project-overlay-status > "$root/staged.json"
python3 - "$root/pre.json" "$root/staged.json" <<'PY'
import json,sys
a,b=[json.load(open(p)) for p in sys.argv[1:]]
assert a["overlay"] is None
assert b["baseline"]==a["baseline"]
assert b["overlay"] and b["overlay"]!=b["baseline"]
PY
# Invalid operations must leave the staged root untouched.
if "$BIN" project-write base.txt "$root/input-b"; then exit 1; fi
if "$BIN" project-write alias/new "$root/input-b"; then exit 1; fi
if "$BIN" project-write docs "$root/input-b" --replace; then exit 1; fi
if "$BIN" project-remove docs; then exit 1; fi
if "$BIN" project-write '.jj/never' "$root/input-b"; then exit 1; fi
if "$BIN" project-write '' "$root/input-b"; then exit 1; fi
if "$BIN" project-remove missing.txt; then exit 1; fi
"$BIN" project-overlay-status > "$root/after-rejected.json"
cmp "$root/staged.json" "$root/after-rejected.json"
find "$root/repo/.jj/repo/op_heads" -type f -print | sort > "$root/op.after"
cmp "$root/op.before" "$root/op.after"
test -z "$(find . -mindepth 1 -maxdepth 1 ! -name .jj -print -quit)"
# A read-only FUSE mount of the writable projection should see its latest
# staged tree while a previously opened descriptor stays pinned to its root.
# This does NOT exercise writes through FUSE.
if [[ "${REQUIRE_FUSE:-0}" == 1 ]]; then
    test -c /dev/fuse
    mkdir "$root/mount"
    "$BIN" project-mount "$root/mount" > "$root/mount.log" 2>&1 &
    mpid=$!
    cleanup() {
        if mountpoint -q "$root/mount"; then fusermount3 -u "$root/mount"; fi
        if kill -0 "$mpid" 2>/dev/null; then kill "$mpid"; fi
        wait "$mpid" || true
    }
    trap cleanup EXIT
    for _ in $(seq 1 100); do
        if mountpoint -q "$root/mount"; then break; fi
        kill -0 "$mpid" || { cat "$root/mount.log"; exit 1; }
        sleep 0.2
    done
    mountpoint -q "$root/mount"
    python3 - "$root" "$BIN" <<'PY'
import sys,subprocess
from pathlib import Path
root=Path(sys.argv[1]); binary=sys.argv[2]; mount=root/"mount"
assert (mount/"run.sh").stat().st_mode & 0o111
assert not (mount/"gone.txt").exists()
with open(mount/"base.txt","rb",buffering=0) as f:
    assert f.read(1)==b"e"
    subprocess.check_call([binary,"project-write","base.txt",str(root/"input-b"),"--replace"])
    assert (mount/"base.txt").read_bytes()==b"second\n"
    assert f.read()==b"dited\n"
    try: (mount/"new").write_bytes(b"forbidden")
    except OSError: pass
    else: raise AssertionError("FUSE unexpectedly writable")
PY
    cleanup
    trap - EXIT
    cp "$root/input-b" "$root/final-base"
    echo "WRITABLE_OVERLAY_READONLY_FUSE_PASS"
else
    cp "$root/input-a" "$root/final-base"
fi
# status shows the staged edits and leaves them staged. Nothing is written.
saved_state() (
    cd "$root"
    sha256sum projected/.jj/working_copy/projection.json
    find repo/.jj/repo -type f ! -path '*/store/slice-chunks/*' \
        ! -name lock ! -name '*.lock' -print0 | LC_ALL=C sort -z | xargs -0 sha256sum
)
staged_hint='Hint: The projection has staged edits that are not in `@` yet. The next command that saves the workspace, such as `slicevcs commit`, records them.'
# Writes the index, if it is not there yet. The staged edits stay staged.
"$BIN" log --ignore-working-copy -r @ --no-graph -T commit_id > /dev/null
saved_state > "$root/saved.before"
"$BIN" status > "$root/status.txt"
cat "$root/status.txt"
saved_state > "$root/saved.after"
diff "$root/saved.before" "$root/saved.after"
(cd "$root"; sha256sum saved.before saved.after)
printf '%s\n' 'M base.txt' 'A fresh/new.bin' 'D gone.txt' 'A one.bin' 'A run.sh' 'A two.bin' > "$root/changes.expected"
grep -E '^[A-Z] ' "$root/status.txt" | diff "$root/changes.expected" -
grep -qxF "$staged_hint" "$root/status.txt"
# Every diff form that names @ shows the staged content. No form writes.
unchanged() {
    saved_state | diff "$root/saved.before" - || { echo "saved state changed: $1"; exit 1; }
}
# shows EXPECTED ARGUMENTS...: the change lines of the command are those in EXPECTED.
shows() {
    local expected=$1
    shift
    printf -- '--- %s\n' "$*"
    "$BIN" "$@" > "$root/out.txt"
    cat "$root/out.txt"
    sed -n '/^[A-Z] /p' "$root/out.txt" | diff "$expected" -
    unchanged "$*"
}
printf '%s\n' 'M base.txt' 'D fresh/new.bin' 'A gone.txt' 'D one.bin' 'D run.sh' 'D two.bin' > "$root/reverse.expected"
printf '%s\n' 'A alias' 'A base.txt' 'A docs/keep' 'A fresh/new.bin' 'A one.bin' 'A run.sh' 'A two.bin' > "$root/range.expected"
printf '%s\n' 'A alias' 'A base.txt' 'A docs/keep' 'A gone.txt' > "$root/parent.expected"
printf '%s\n' 'A fresh/new.bin' > "$root/path.expected"
: > "$root/empty.expected"
shows "$root/changes.expected" st
grep -qxF "$staged_hint" "$root/out.txt"
shows "$root/changes.expected" diff --summary
# diff prints no hint.
cmp "$root/changes.expected" "$root/out.txt"
shows "$root/changes.expected" diff --summary -r @
shows "$root/range.expected" diff --summary -r '@-::@'
shows "$root/changes.expected" diff --summary --from "$BASE"
shows "$root/changes.expected" diff --summary --from "$BASE" --to @
shows "$root/empty.expected" diff --summary --to @
shows "$root/reverse.expected" diff --summary --to "$BASE"
shows "$root/reverse.expected" diff --summary --from @ --to "$BASE"
shows "$root/path.expected" diff --summary fresh/new.bin
shows "$root/changes.expected" diff -T 'status_char ++ " " ++ path ++ "\n"'
"$BIN" diff --git base.txt > "$root/out.txt"
cat "$root/out.txt"
grep -qxF -- '-base' "$root/out.txt"
grep -qxF "+$(cat "$root/final-base")" "$root/out.txt"
unchanged 'diff --git base.txt'
"$BIN" diff --git > "$root/out.txt"
grep -qxF 'new file mode 100755' "$root/out.txt"
grep -qxF 'deleted file mode 100644' "$root/out.txt"
unchanged 'diff --git'
"$BIN" diff --stat > "$root/out.txt"
cat "$root/out.txt"
grep -q '^6 files changed, ' "$root/out.txt"
unchanged 'diff --stat'
# An external tool gets the staged file.
"$BIN" diff --tool cat --config 'merge-tools.cat.diff-args=["$right/base.txt"]' > "$root/out.txt"
cmp "$root/final-base" "$root/out.txt"
unchanged 'diff --tool'
# These forms do not name the staged @. They show committed content.
shows "$root/parent.expected" diff --summary -r @-
shows "$root/empty.expected" diff --summary --ignore-working-copy
shows "$root/empty.expected" diff --summary --at-op @-
# Several heads with @ are refused while edits are staged.
if "$BIN" diff --summary -r 'default@|@' > "$root/out.txt" 2> "$root/err.txt"; then exit 1; fi
cat "$root/err.txt"
grep -qF 'Cannot show staged edits for several heads that include `@`' "$root/err.txt"
test ! -s "$root/out.txt"
unchanged 'diff -r default@|@'
# A child of @ shows its own committed change, which is empty.
"$BIN" new --no-edit --ignore-working-copy @
child=$("$BIN" log --ignore-working-copy -r 'children(@)' --no-graph -T commit_id)
saved_state > "$root/saved.before"
shows "$root/empty.expected" diff --summary -r "$child"
# In an ordinary workspace diff still warns about a file that is too large.
(
    cd "$root/repo"
    head -c 2000 /dev/zero > big.bin
    "$BIN" diff --summary --config snapshot.max-new-file-size=1000 2> "$root/err.txt"
    cat "$root/err.txt"
    grep -qF 'Refused to snapshot some files:' "$root/err.txt"
    grep -qF 'big.bin' "$root/err.txt"
    rm big.bin
)
echo "STAGED_DIFF_PASS packed=${PACKED_TREES:-0}"
# Unclear states are refused while edits are staged. Nothing changes.
op_heads() { find "$root/repo/.jj/repo/op_heads/heads" -type f ! -name lock | wc -l; }
# refuses TEXT ARGUMENTS...: the command fails, says TEXT and changes nothing.
refuses() {
    local text=$1
    shift
    printf -- '--- %s\n' "$*"
    if "$BIN" "$@" > "$root/out.txt" 2> "$root/err.txt"; then exit 1; fi
    cat "$root/err.txt"
    grep -qF -- "$text" "$root/err.txt"
    test ! -s "$root/out.txt"
    unchanged "$*"
}
# Several operation heads: a command at an earlier operation makes the second one.
"$BIN" bookmark create side -r "$BASE" --at-op @-
test "$(op_heads)" -eq 2
saved_state > "$root/saved.before"
refuses 'slicevcs log --ignore-working-copy' status
refuses 'slicevcs log --ignore-working-copy' diff --summary
test "$(op_heads)" -eq 2
"$BIN" log --ignore-working-copy -r @ --no-graph -T commit_id > /dev/null
test "$(op_heads)" -eq 1
saved_state > "$root/saved.before"
shows "$root/changes.expected" status
grep -qxF "$staged_hint" "$root/out.txt"
# A stale workspace: @ gets another tree, and the projection is not updated.
operation=$("$BIN" op log --ignore-working-copy --no-graph -n1 -T id)
"$BIN" restore --from 'root()' --into @ --ignore-working-copy
saved_state > "$root/saved.before"
for command in status 'diff --summary'; do
    refuses 'The working copy is stale' $command
    refuses 'The working copy is stale' $command --config snapshot.auto-update-stale=true
done
"$BIN" project-read base.txt > "$root/actual"
cmp "$root/final-base" "$root/actual"
"$BIN" op restore "$operation" --ignore-working-copy
saved_state > "$root/saved.before"
shows "$root/changes.expected" status
# An unexpected file in the control folder.
touch unexpected-local-file
refuses 'unexpected file in projected workspace control directory' status
refuses 'unexpected file in projected workspace control directory' diff --summary
rm unexpected-local-file
# status during project-write shows the state before or after each write.
(
    for i in $(seq -w 1 10); do "$BIN" project-write "race/$i.txt" "$root/input-a"; done
) &
writer=$!
overlaps=0
for i in $(seq 1 10); do
    "$BIN" status > "$root/out.txt"
    sed -n '/^[A-Z] /p' "$root/out.txt" > "$root/lines.txt"
    sed '/^A race\//d' "$root/lines.txt" | diff "$root/changes.expected" -
    seen=$(sed -n '/^A race\//p' "$root/lines.txt" | wc -l)
    sed -n '/^A race\//p' "$root/lines.txt" |
        diff <(for ((j = 1; j <= seen; j++)); do printf 'A race/%02d.txt\n' "$j"; done) -
    grep -qxF "$staged_hint" "$root/out.txt"
    grep -q '^Parent commit (@-): ' "$root/out.txt"
    echo "status $i saw $seen of the new files"
    if [[ "$seen" -lt 10 ]]; then overlaps=$((overlaps + 1)); fi
done
wait "$writer"
# At least one status ran before the last write.
test "$overlaps" -gt 0
"$BIN" status > "$root/out.txt"
test "$(grep -c '^A race/' "$root/out.txt")" -eq 10
echo "STAGED_REFUSAL_PASS packed=${PACKED_TREES:-0}"
# commit still saves the staged edits.
"$BIN" commit -m staged-edits
"$BIN" project-overlay-status > "$root/snapshot.json"
python3 - "$root/snapshot.json" <<'PY'
import json,sys
s=json.load(open(sys.argv[1])); assert s["overlay"] is None
PY
REV=$("$BIN" log -r '@-' --no-graph -T commit_id)
for path in fresh/new.bin one.bin two.bin; do
    "$BIN" file show -r "$REV" "$path" > "$root/reopened"
    if [[ "$path" == one.bin ]]; then cmp "$root/input-a" "$root/reopened"; else cmp "$root/input-b" "$root/reopened"; fi
done
"$BIN" file show -r "$REV" base.txt > "$root/reopened"
cmp "$root/final-base" "$root/reopened"
"$BIN" file show -r "$BASE" base.txt > "$root/reopened"
cmp "$root/original" "$root/reopened"
"$BIN" file show -r "$BASE" gone.txt > "$root/reopened"
cmp "$root/repo/gone.txt" "$root/reopened"
if "$BIN" file show -r "$REV" gone.txt; then exit 1; fi
test -z "$(find . -mindepth 1 -maxdepth 1 ! -name .jj -print -quit)"
# Staged edits that undo the changes of @ give an empty list, and the hint.
"$BIN" project-write base.txt "$root/input-exec" --replace
"$BIN" log -r @ --no-graph -T commit_id > /dev/null
"$BIN" project-write base.txt "$root/final-base" --replace
saved_state > "$root/saved.before"
"$BIN" status > "$root/status.txt"
cat "$root/status.txt"
saved_state > "$root/saved.after"
diff "$root/saved.before" "$root/saved.after"
grep -qxF 'The working copy has no changes.' "$root/status.txt"
if grep -E '^[A-Z] ' "$root/status.txt"; then exit 1; fi
grep -qxF "$staged_hint" "$root/status.txt"
echo "STAGED_STATUS_PASS packed=${PACKED_TREES:-0}"
# A rename in staged edits, with another staged edit, is one rename.
"$BIN" commit -m undone-edits
renamed_base=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" project-read docs/keep > "$root/input-keep"
"$BIN" project-remove docs/keep
"$BIN" project-write docs/kept "$root/input-keep"
"$BIN" project-write base.txt "$root/input-exec" --replace
printf '%s\n' 'M base.txt' 'R docs/{keep => kept}' > "$root/renamed.expected"
printf '%s\n' 'M base.txt' 'R docs/{kept => keep}' > "$root/renamed-back.expected"
"$BIN" log --ignore-working-copy -r @ --no-graph -T commit_id > /dev/null
saved_state > "$root/saved.before"
shows "$root/renamed.expected" status
grep -qxF "$staged_hint" "$root/out.txt"
shows "$root/renamed.expected" diff --summary
shows "$root/renamed-back.expected" diff --summary --to "$renamed_base"
"$BIN" commit -m staged-rename
"$BIN" show --summary @- > "$root/out.txt"
cat "$root/out.txt"
sed -n '/^[A-Z] /p' "$root/out.txt" | diff "$root/renamed.expected" -
echo "STAGED_RENAME_PASS packed=${PACKED_TREES:-0}"
# Staged edits on a merge show the same renames before and after the save.
# x is only in the left parent, so its move is a removal and an addition. Both
# parents have docs/kept, so its move is a rename.
merge_base=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" project-write x "$root/input-a"
"$BIN" commit -m left
left=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" new "$merge_base"
"$BIN" project-write side "$root/input-b"
"$BIN" commit -m right
right=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" new "$left" "$right"
"$BIN" project-read docs/kept > "$root/input-keep"
"$BIN" project-remove x
"$BIN" project-write z "$root/input-a"
"$BIN" project-remove docs/kept
"$BIN" project-write docs/moved "$root/input-keep"
printf '%s\n' 'R docs/{kept => moved}' 'D x' 'A z' > "$root/merge.expected"
"$BIN" log --ignore-working-copy -r @ --no-graph > /dev/null
saved_state > "$root/saved.before"
shows "$root/merge.expected" status
grep -qxF "$staged_hint" "$root/out.txt"
shows "$root/merge.expected" diff --summary
# log saves the staged edits.
"$BIN" log -r @ --no-graph > /dev/null
saved_state > "$root/saved.before"
shows "$root/merge.expected" status
if grep -qxF "$staged_hint" "$root/out.txt"; then exit 1; fi
shows "$root/merge.expected" diff --summary
echo "STAGED_MERGE_RENAME_PASS packed=${PACKED_TREES:-0}"
echo "WRITABLE_OVERLAY_CLI_PASS"
