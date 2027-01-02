#!/usr/bin/env bash
# File content reads of the diff commands, with equal, very wide and very deep
# trees. The counter is in the real command. `diff --git` shows that it counts.
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
wide=${WIDE_FILES:-10000}
deep=${DEEP_LEVELS:-200}
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
unset SLICEVCS_REPORT_CONTENT_READS
out="$WORKROOT/diff-reads"
mkdir -p "$JJ_CONFIG_DIR" "$out/repo"
cd "$out/repo"
"$BIN" init-slice

# `wide` files with equal bytes in one folder, and `deep` folders in each other.
bottom="deep/$(printf 'd/%.0s' $(seq 2 "$deep"))leaf"
changed=$(printf 'wide/f%05d' $((wide / 2)))
mkdir -p wide "$(dirname "$bottom")"
python3 - "$wide" <<'PY'
import sys
from pathlib import Path
for i in range(int(sys.argv[1])):
    Path(f"wide/f{i:05d}").write_bytes(b"same bytes\n")
PY
printf 'bottom A\n' > "$bottom"
printf 'root A\n' > root-file
printf 'the file that moves\n' > moved-old
test "$(find wide -type f | wc -l)" -eq "$wide"

id() { "$BIN" log --no-graph -r "$1" -T commit_id; }
"$BIN" commit -m A
a=$(id @-)
printf 'root B\n' > root-file
"$BIN" commit -m B
b=$(id @-)
"$BIN" commit -m C
c=$(id @-)
test "$b" != "$c"
printf 'wide D\n' > "$changed"
printf 'bottom D\n' > "$bottom"
"$BIN" commit -m D
d=$(id @-)

failed=()
# run CASE ARGUMENTS...: the command with the report. Sets `reads` and `ms`.
run() {
    local name=$1 start rc=0
    shift
    start=$(date +%s%N)
    SLICEVCS_REPORT_CONTENT_READS=1 "$BIN" "$@" > "$out/$name.out" 2> "$out/$name.err" || rc=$?
    ms=$((($(date +%s%N) - start) / 1000000))
    cat "$out/$name.err" >&2
    if [[ $rc != 0 ]]; then failed+=("$name: exit $rc"); fi
    reads=$(sed -n 's/^slicevcs: content_reads=\([0-9][0-9]*\)$/\1/p' "$out/$name.err")
    if ! [[ "$reads" =~ ^[0-9]+$ ]]; then
        failed+=("$name: no single report line")
        reads=none
    fi
}
# report CASE TREE_READS: one line for each case. `-` means not measured.
report() {
    echo "DIFF_READS case=$1 wide=$wide deep=$deep tree_reads=$2 content_reads=$reads ms=$ms"
}
# zero CASE: no file content was opened.
zero() {
    report "$1" -
    if [[ "$reads" != 0 ]]; then failed+=("$1: content reads $reads"); fi
}
# revisions CASE BEFORE AFTER CONDITION: `diff-revisions`. The Python condition
# holds for its counts `c` and its changed paths `p`.
revisions() {
    local tree_reads
    run "$1" diff-revisions "$2" "$3"
    cat "$out/$1.out"
    if ! tree_reads=$(python3 - "$out/$1.out" "$reads" "$4" <<'PY'
import json, sys
lines = [json.loads(line) for line in open(sys.argv[1])]
last = lines[-1]
assert last["record"] == "complete", last
c = last["counts"]
p = sorted(line["path"] for line in lines if line["record"] == "change")
print(c["tree_reads"])
assert last["file_payload_reads"] == 0 and sys.argv[2] == "0", (last, sys.argv[2])
assert eval(sys.argv[3]), (c, p)
PY
    ); then failed+=("$1: wrong result"); fi
    report "$1" "${tree_reads:-none}"
}
# shows CASE LINE: the output has this line.
shows() {
    cat "$out/$1.out"
    if ! grep -qxF -- "$2" "$out/$1.out"; then failed+=("$1: no line '$2'"); fi
}

revisions equal-revision "$a" "$a" "p == [] and c['tree_reads'] == 0"
revisions equal-trees "$b" "$c" "p == [] and c['tree_reads'] == 0"
revisions change-elsewhere "$a" "$b" \
    "p == ['root-file'] and c['tree_reads'] <= 4 and c['equal_subtrees_skipped'] >= 2"
revisions change-inside "$b" "$d" \
    "p == ['$bottom', '$changed'] and $wide + $deep <= c['entries_compared'] <= $wide + $deep + 10"

run status-clean status
shows status-clean 'The working copy has no changes.'
zero status-clean
run diff-equal-trees diff --from "$b" --to "$c"
if [[ -s "$out/diff-equal-trees.out" ]]; then failed+=("diff-equal-trees: output not empty"); fi
zero diff-equal-trees
# E: one file moved. `status` records the move in `@`.
mv moved-old moved-new
run status-rename status
shows status-rename 'R {moved-old => moved-new}'
zero status-rename
run summary-rename diff --summary
shows summary-rename 'R {moved-old => moved-new}'
zero summary-rename

# The positive control: a command that reads content must count it.
run control diff --git --from "$a" --to "$b"
shows control '+root B'
report control -
if ! [[ "$reads" =~ ^[1-9][0-9]*$ ]]; then failed+=("control: the counter did not count"); fi

# A merge of two edits of one file: the clean status reads it to join the parents.
"$BIN" new "$a"
printf '1\n2\n3\n4\n5\n' > joined
ln -s target-a link
"$BIN" commit -m 'join base'
join=$(id @-)
sed 's/^1$/left/' joined > "$out/left"
sed 's/^5$/right/' joined > "$out/right"
cp "$out/left" joined
"$BIN" commit -m left
left=$(id @-)
"$BIN" new "$join"
cp "$out/right" joined
"$BIN" commit -m right
"$BIN" new "$left" "$(id @-)"
run merge-control status
shows merge-control 'The working copy has no changes.'
report merge-control -
if ! [[ "$reads" =~ ^[1-9][0-9]*$ ]]; then failed+=("merge-control: no content read"); fi
# The targets of a changed symlink count too. This commit has one parent and no
# other change, so only the two targets are read.
"$BIN" new "$join"
ln -sfn target-b link
"$BIN" status > /dev/null
run link-control diff --git
shows link-control '+target-b'
report link-control -
if [[ "$reads" != 2 ]]; then failed+=("link-control: $reads content reads, not 2"); fi

# Without the variable there is no report line, and the output is the same.
"$BIN" diff --git --from "$a" --to "$b" > "$out/quiet.out" 2> "$out/quiet.err"
cmp "$out/control.out" "$out/quiet.out"
"$BIN" diff-revisions "$a" "$b" > "$out/quiet-revisions.out" 2>> "$out/quiet.err"
cmp "$out/change-elsewhere.out" "$out/quiet-revisions.out"
"$BIN" status >> "$out/quiet.out" 2>> "$out/quiet.err"
cat "$out/quiet.err" >&2
if grep -q 'content_reads=' "$out/quiet.err"; then failed+=("report line without the variable"); fi
# A failed command also reports, and it still fails.
if SLICEVCS_REPORT_CONTENT_READS=1 "$BIN" diff-revisions 00 00 2> "$out/failed.err"; then
    failed+=("diff-revisions accepted a short ID")
fi
cat "$out/failed.err" >&2
if ! grep -qxF 'slicevcs: content_reads=0' "$out/failed.err"; then failed+=("no report after a failure"); fi

if [[ ${#failed[@]} != 0 ]]; then
    printf 'DIFF_READS_FAILED %s\n' "${failed[@]}"
    exit 1
fi
echo "DIFF_READS_PASS wide=$wide deep=$deep"
