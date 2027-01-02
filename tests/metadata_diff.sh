#!/usr/bin/env bash
# Trusted local immutable metadata diff; no checkout or content read.
set -euo pipefail
umask 022
: "${BIN:?exact SliceVCS binary}" "${WORKROOT:?isolated scratch}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT/metadata-diff"
cd "$WORKROOT/metadata-diff"
mkdir repo
cd repo
"$BIN" init-slice
mkdir unchanged wide type removed-dir
python3 - <<'PY'
from pathlib import Path
for i in range(4096):
    Path(f"unchanged/f{i:05d}").write_bytes(b"unchanged-data")
for i in range(1024):
    Path(f"wide/f{i:05d}").write_bytes(b"wide-data")
Path("binary").write_bytes(bytes(range(256))*4096)
PY
printf 'one\n' > mode-only
printf 'rename\n' > rename-a
printf 'one\n' > text
printf 'old type\n' > type/inside
printf 'remove\n' > removed-dir/file
ln -s text link
"$BIN" commit -m A
a=$("$BIN" log -r '@-' --no-graph -T commit_id)
chmod +x mode-only
printf 'two\n' > text
python3 - <<'PY'
from pathlib import Path
p=Path("binary")
b=bytearray(p.read_bytes());b[1234]=42;p.write_bytes(b)
PY
printf 'new\n' > wide/f00512
mv rename-a rename-b
rm link;ln -s mode-only link
rm type/inside;rmdir type;printf 'new type\n' > type
rm removed-dir/file;rmdir removed-dir
mkdir added-dir;printf 'added\n' > added-dir/file
"$BIN" commit -m B
b=$("$BIN" log -r '@-' --no-graph -T commit_id)
[[ "$a" =~ ^[0-9a-f]{128}$ && "$b" =~ ^[0-9a-f]{128}$ && "$a" != "$b" ]]
printf 'dirty workspace must survive\n' > mode-only
state() {
  sha256sum mode-only
  find .jj/repo/op_heads .jj/repo/store/commits -type f -print0 | sort -z | xargs -0 -r sha256sum
}
state > ../before
"$BIN" diff-revisions "$a" "$a" > ../identical.jsonl
/usr/bin/time -f "METADATA_DIFF_WALL=%e METADATA_DIFF_PEAK_RSS_KB=%M" -o ../diff.time "$BIN" diff-revisions "$a" "$b" > ../diff.jsonl
cat ../diff.time
"$BIN" diff-revisions "$a" "$b" > ../repeat.jsonl
cmp ../diff.jsonl ../repeat.jsonl
(cd wide && "$BIN" diff-revisions "$a" "$b") > ../elsewhere.jsonl
cmp ../diff.jsonl ../elsewhere.jsonl
# One below the 12 records.
if "$BIN" diff-revisions "$a" "$b" --max-changes 11 > ../limited.jsonl; then exit 1; fi
if "$BIN" diff-revisions "${a:0:12}" "$b" > ../invalid.jsonl; then exit 1; fi
state > ../after
cmp ../before ../after
python3 - <<'PY'
import json
from pathlib import Path
def read(name): return [json.loads(x) for x in Path("../"+name+".jsonl").read_text().splitlines()]
eq=read("identical")
assert len(eq)==2 and eq[0]["record"]=="header" and eq[-1]["record"]=="complete",eq
assert eq[-1]["counts"]["tree_reads"]==0 and eq[-1]["counts"]["equal_subtrees_skipped"]==1 and eq[-1]["counts"]["changes"]==0,eq
d=read("diff");assert d[-1]["record"]=="complete",d
assert d[0]=={"record":"header","format":"slicevcs-metadata-diff-v2","trusted_local_only":True},d[0]
paths=[x["path"] for x in d if x["record"]=="change"]
assert paths==sorted(paths,key=str.encode),paths
rows={x["path"]:x for x in d if x["record"]=="change"}
assert len(rows)==len(paths)==d[-1]["counts"]["changes"]==12,d
expected={"added-dir":"added","added-dir/file":"added","binary":"modified","link":"modified","mode-only":"modified","removed-dir":"removed","removed-dir/file":"removed","rename-b":"renamed","text":"modified","type":"type_changed","type/inside":"removed","wide/f00512":"modified"}
assert {p:x["change"] for p,x in rows.items()}==expected,rows
assert {p:x["old_path"] for p,x in rows.items() if "old_path" in x}=={"rename-b":"rename-a"},rows
assert rows["rename-b"]["content_changed"] is False and rows["rename-b"]["executable_changed"] is False
assert rows["mode-only"]["content_changed"] is False and rows["mode-only"]["executable_changed"] is True
assert rows["binary"]["content_changed"] is True and rows["binary"]["executable_changed"] is False
assert rows["link"]["before"]["kind"]=="symlink" and rows["link"]["content_changed"] is True
assert rows["type"]["before"]["kind"]=="directory" and rows["type"]["after"]["kind"]=="file"
s=d[-1];assert s["file_payload_reads"]==0 and s["counts"]["equal_subtrees_skipped"]>=1 and s["counts"]["tree_reads"]<=7,s
assert s["counts"]["entries_compared"]<1100,s
assert Path("../limited.jsonl").read_bytes()==b""
print(json.dumps(s,sort_keys=True))
PY
echo 'DIFF_FORMAT_PASS one record for a rename; path order; equal bytes from another folder; nothing printed past the limit'
# All change types against Git. One program writes version A of a folder and
# changes it to version B. A native and a Git repository both run it.
base="$WORKROOT/metadata-diff"
mkdir "$base/git" "$base/native" "$base/oracle"
cat > "$base/tree.py" <<'PY'
import os, sys
from pathlib import Path

def write(path, data, mode=0o644):
    file = Path(path)
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_bytes(data)
    file.chmod(mode)

def link(target, path):
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    os.symlink(target, path)

def move(old, new):
    Path(new).parent.mkdir(parents=True, exist_ok=True)
    os.rename(old, new)

ODD = 'name/old sp "q" \u00e9'

def version_a():
    write("text/removed", b"removed text\n")
    write("text/modified", b"modified text, A\n")
    write("binary/removed", b"\0removed\xff" * 64)
    write("binary/modified", b"\0modified A\xff" * 64)
    write("mode/only", b"mode only\n")
    write("mode/and-content", b"mode and content, A\n")
    link("target-a", "link/changed")
    link("removed-target", "link/removed")
    write("type/to-link", b"a file that becomes a link\n")
    link("a-link", "type/to-file")
    write("swap/file", b"a file that becomes a folder\n")
    write("swap/folder/inner", b"a folder that becomes a file\n")
    write("swap/other", b"a file that becomes a folder with other bytes\n")
    write("move/file", b"a moved file\n")
    link("moved-target", "move/link")
    write("move/tool", b"a moved tool\n", 0o755)
    write("move/mode", b"moved and made executable\n")
    write("move/empty", b"")
    write("copy/source", b"a copied file\n")
    # The first two rows of the table of what Git does.
    write("p/name", b"row one\n")
    write("s/a", b"row two\n")
    write("s/b", b"row two\n")
    # `a.txt` is before `a/b` in byte order.
    write("a.txt", b"path order\n")
    write("a/b", b"path order\n")
    write("name/sp ace", b"a space\n")
    write('name/qu"ote', b"a quote\n")
    write("name/\u00e9", b"an accent\n")
    write(ODD, b"a moved odd name\n")

def version_b():
    os.remove("text/removed")
    write("text/added", b"added text\n")
    write("text/modified", b"modified text, B\n")
    os.remove("binary/removed")
    write("binary/added", b"\0added\xff" * 64)
    write("binary/modified", b"\0modified B\xff" * 64)
    os.chmod("mode/only", 0o755)
    write("mode/and-content", b"mode and content, B\n", 0o755)
    os.remove("link/changed")
    link("target-b", "link/changed")
    os.remove("link/removed")
    link("added-target", "link/added")
    os.remove("type/to-link")
    link("elsewhere", "type/to-link")
    os.remove("type/to-file")
    write("type/to-file", b"a link that became a file\n")
    os.remove("swap/file")
    write("swap/file/inner", b"a file that becomes a folder\n")
    os.remove("swap/folder/inner")
    os.rmdir("swap/folder")
    write("swap/folder", b"a folder that becomes a file\n")
    os.remove("swap/other")
    write("swap/other/inner", b"other bytes\n")
    move("move/file", "moved/file")
    move("move/link", "moved/link")
    move("move/tool", "moved/tool")
    move("move/mode", "moved/mode")
    os.chmod("moved/mode", 0o755)
    move("move/empty", "moved/empty")
    write("copy/target", b"a copied file\n")
    os.remove("p/name")
    write("a/other", b"row one\n")
    write("z/name", b"row one\n")
    os.remove("s/a")
    os.remove("s/b")
    write("t/b", b"row two\n")
    write("t/c", b"row two\n")
    os.remove("a.txt")
    os.remove("a/b")
    write("x", b"path order\n")
    write("name/sp ace", b"a space, changed\n")
    os.remove('name/qu"ote')
    write("name/\u00e9", b"an accent, changed\n")
    move(ODD, 'name/new sp "q" \u00e9')

{"a": version_a, "b": version_b}[sys.argv[1]]()
PY
oracle_git() {
    GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git -C "$base/git" -c user.name=SliceVCS-Test \
        -c user.email=slicevcs-test@example.invalid -c core.excludesFile=/dev/null "$@"
}
oracle_git init -q
for side in a b; do
    (cd "$base/git" && python3 -I ../tree.py "$side")
    oracle_git add -A
    oracle_git commit -qm "$side"
done
oracle_git diff -M100% --no-rename-empty --raw -z --no-abbrev HEAD~1 HEAD > "$base/oracle/ab.git"
oracle_git diff -M100% --no-rename-empty --raw -z --no-abbrev HEAD HEAD~1 > "$base/oracle/ba.git"
cd "$base/native"
"$BIN" init-slice
python3 -I ../tree.py a
"$BIN" commit -m A
python3 -I ../tree.py b
"$BIN" status > ../oracle/ab.status
"$BIN" commit -m B
a=$("$BIN" log -r '@--' --no-graph -T commit_id)
b=$("$BIN" log -r '@-' --no-graph -T commit_id)
# For B to A, the working copy gets version A on top of B.
find . -mindepth 1 -maxdepth 1 ! -name .jj -exec rm -rf -- {} +
python3 -I ../tree.py a
"$BIN" status > ../oracle/ba.status
# The last field is the line that `diff --summary` prints for the entry.
template='status_char ++ "\t" ++ source.path() ++ "\t" ++ target.path() ++ "\t" ++ source.file_type()
    ++ "\t" ++ source.executable() ++ "\t" ++ target.file_type() ++ "\t" ++ target.executable()
    ++ "\t" ++ status_char ++ " " ++ display_diff_path ++ "\n"'
for direction in "ab $a $b" "ba $b $a"; do
    read -r name from to <<< "$direction"
    "$BIN" diff-revisions "$from" "$to" > "../oracle/$name.jsonl"
    "$BIN" diff --from "$from" --to "$to" -T "$template" > "../oracle/$name.template"
done
"$BIN" diff --from "$a" --to "$b" --summary > ../oracle/ab.summary
"$BIN" diff --from "$b" --to @ --summary > ../oracle/ba.summary
cd "$base/oracle"
python3 -I - <<'PY'
import json
from pathlib import Path

LETTER = {"added": "A", "removed": "D", "modified": "M", "type_changed": "T", "renamed": "R"}
# A side is (kind, executable), or None.
MODE = {"000000": None, "100644": ("file", False), "100755": ("file", True), "120000": ("symlink", False)}

def lines(name):
    return Path(name).read_text(encoding="utf-8").splitlines()

# (letter, old path, path, before, after, content changed)
def git(name):
    fields = iter(Path(name).read_bytes().decode().split("\0")[:-1])
    rows = []
    for head in fields:
        old_mode, new_mode, old_id, new_id, status = head[1:].split(" ")
        assert status in ("A", "D", "M", "T", "R100"), status
        first = next(fields)
        old, path = (first, next(fields)) if status == "R100" else (None, first)
        before, after = MODE[old_mode], MODE[new_mode]
        changed = old_id != new_id if before and after and before[0] == after[0] else None
        rows.append((status[0], old, path, before, after, changed))
    return rows

# The same from `diff-revisions`. Folder records are left out, and a change
# between file and folder is read as its file side.
def revisions(name):
    def side(value):
        if value is None or value["kind"] == "directory":
            return None
        return (value["kind"], value.get("executable", False))
    records = [json.loads(line) for line in lines(name)]
    assert records[-1]["record"] == "complete", records[-1]
    rows = []
    for record in records[1:-1]:
        before, after = side(record["before"]), side(record["after"])
        if before is None and after is None:
            continue
        letter = LETTER[record["change"]]
        if letter == "T" and (before is None or after is None):
            letter = "A" if before is None else "D"
        files = before is not None and after is not None and before[0] == after[0] == "file"
        assert record["executable_changed"] == (before[1] != after[1] if files else None), record
        rows.append((letter, record.get("old_path"), record["path"], before, after, record["content_changed"]))
    return rows

# (letter, old path, path, before, after) and the summary line of each entry.
def templated(name):
    rows, summary = [], []
    for line in lines(name):
        letter, source, path, old_kind, old_bit, kind, bit, shown = line.split("\t")
        assert letter == "R" or source == path, line
        rows.append((letter, source if letter == "R" else None, path,
                     (old_kind, old_bit == "true") if old_kind else None,
                     (kind, bit == "true") if kind else None))
        summary.append(shown)
    return rows, summary

def compare(what, got, expected):
    got, expected = sorted(got, key=repr), sorted(expected, key=repr)
    if got != expected:
        raise SystemExit(f"{what} differs\n"
                         f"only here: {[x for x in got if x not in expected]}\n"
                         f"only expected: {[x for x in expected if x not in got]}\n"
                         f"counts: {len(got)} and {len(expected)}")

def changes(name):
    return [line for line in lines(name) if line[1:2] == " " and line[0].isupper()]

for direction in ("ab", "ba"):
    expected = git(direction + ".git")
    assert {row[0] for row in expected} == {"A", "D", "M", "T", "R"}, expected
    assert len(expected) > 20, len(expected)
    compare(f"{direction} diff-revisions", revisions(direction + ".jsonl"), expected)
    # `diff` has the letter M for a type change. The kinds show which it is.
    rows, summary = templated(direction + ".template")
    compare(f"{direction} diff", rows,
            [("M" if row[0] == "T" else row[0],) + row[1:5] for row in expected])
    compare(f"{direction} diff --summary", lines(direction + ".summary"), summary)
    compare(f"{direction} status", changes(direction + ".status"), lines(direction + ".summary"))
    print(f"compared {len(expected)} changes with Git, {direction}")
PY
echo 'GIT_ORACLE_PASS'
echo 'METADATA_DIFF_PASS exact JSONL metadata paths and flags; unchanged wide subtree pruned; no worktree mutation'
