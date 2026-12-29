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
if "$BIN" diff-revisions "$a" "$b" --max-changes 1 > ../limited.jsonl; then exit 1; fi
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
rows={x["path"]:x for x in d if x["record"]=="change"}
expected={"added-dir":"added","added-dir/file":"added","binary":"modified","link":"modified","mode-only":"modified","removed-dir":"removed","removed-dir/file":"removed","rename-a":"removed","rename-b":"added","text":"modified","type":"type_changed","type/inside":"removed","wide/f00512":"modified"}
assert {p:x["change"] for p,x in rows.items()}==expected,rows
assert rows["mode-only"]["content_changed"] is False and rows["mode-only"]["executable_changed"] is True
assert rows["binary"]["content_changed"] is True and rows["binary"]["executable_changed"] is False
assert rows["link"]["before"]["kind"]=="symlink" and rows["link"]["content_changed"] is True
assert rows["type"]["before"]["kind"]=="directory" and rows["type"]["after"]["kind"]=="file"
s=d[-1];assert s["file_payload_reads"]==0 and s["counts"]["equal_subtrees_skipped"]>=1 and s["counts"]["tree_reads"]<=7,s
assert s["counts"]["entries_compared"]<1100,s
assert not any(x.get("record")=="complete" for x in read("limited"))
print(json.dumps(s,sort_keys=True))
PY
echo 'METADATA_DIFF_PASS exact JSONL metadata paths and flags; unchanged wide subtree pruned; no worktree mutation'
