#!/usr/bin/env bash
set -euo pipefail
test -n "$BIN" && test -n "$WORKROOT"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$WORKROOT/config"
cd "$WORKROOT/workspace"
B=$("$BIN" log -r @ --no-graph -T commit_id)
A=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" new "$B"
mkdir -p many/nested
python3 - <<'PY'
from pathlib import Path
for i in range(1000):
    Path(f"many/f{i:04d}").write_bytes(b"")
Path("many/nested/value").write_bytes(b"nested projected data\n")
PY
cp many/nested/value "$WORKROOT/nested.expected"
"$BIN" commit -m version-c
C=$("$BIN" log -r '@-' --no-graph -T commit_id)
export C
"$BIN" project-add "$WORKROOT/projected"
cd "$WORKROOT/projected"
test "$(cat .jj/working_copy/type)" = slice-projected-readonly-v1
test ! -e .git
unchanged_store=$(du -sb "$WORKROOT/workspace/.jj/repo/store/slice-chunks" | cut -f1)
assert_control_only() {
    test -z "$(find . -mindepth 1 -maxdepth 1 ! -name .jj -print -quit)"
}
"$BIN" edit "$A"
assert_control_only
"$BIN" project-read sample.bin > "$WORKROOT/project-a"
cmp "$WORKROOT/version-a.bin" "$WORKROOT/project-a"
"$BIN" project-read copy.bin > "$WORKROOT/project-copy"
cmp "$WORKROOT/version-a.bin" "$WORKROOT/project-copy"
"$BIN" project-read sample.bin --offset 249996 --length 20 > "$WORKROOT/project-range"
python3 - <<'PY'
from pathlib import Path
import os
p=Path(os.environ["WORKROOT"])
assert (p/"project-range").read_bytes()==(p/"version-a.bin").read_bytes()[249996:250016]
PY
if "$BIN" project-read many/nested/value > /dev/null; then exit 1; fi
old_root=$(python3 -c 'import json; print(json.load(open(".jj/working_copy/projection.json"))["tree"])')
"$BIN" edit "$C"
assert_control_only
new_root=$(python3 -c 'import json; print(json.load(open(".jj/working_copy/projection.json"))["tree"])')
test "$old_root" != "$new_root"
"$BIN" project-read sample.bin > "$WORKROOT/project-c"
cmp "$WORKROOT/version-b.bin" "$WORKROOT/project-c"
"$BIN" project-read many/nested/value > "$WORKROOT/project-nested"
cmp "$WORKROOT/nested.expected" "$WORKROOT/project-nested"
"$BIN" project-read many/f0999 > "$WORKROOT/empty"
test ! -s "$WORKROOT/empty"
"$BIN" status
assert_control_only
touch unexpected-local-file
if "$BIN" status; then echo "ERROR: unexpected local write was silently ignored"; exit 1; fi
rm unexpected-local-file
"$BIN" edit "$B"
"$BIN" project-read sample.bin > "$WORKROOT/project-b"
cmp "$WORKROOT/version-b.bin" "$WORKROOT/project-b"
assert_control_only
if "$BIN" project-read many/nested/value > /dev/null; then exit 1; fi
"$BIN" edit "$A"
"$BIN" project-read sample.bin > "$WORKROOT/project-a-again"
cmp "$WORKROOT/version-a.bin" "$WORKROOT/project-a-again"
assert_control_only
test "$unchanged_store" = "$(du -sb "$WORKROOT/workspace/.jj/repo/store/slice-chunks" | cut -f1)"
wc -c .jj/working_copy/projection.json
echo "PASS: projected WorkingCopy switches persistent roots; lazy range reads return exact historic content; no working-tree files materialized; chunk store unchanged by switching."
if [[ ! -c /dev/fuse ]] || ! command -v fusermount3 >/dev/null; then
    echo "FUSE_NOT_RUN: runner lacks /dev/fuse or fusermount3; CLI projection passed only."
    exit 0
fi
mkdir "$WORKROOT/mount"
"$BIN" project-mount "$WORKROOT/mount" > "$WORKROOT/logs/fuse.log" 2>&1 &
mount_pid=$!
cleanup_mount() {
    if mountpoint -q "$WORKROOT/mount"; then fusermount3 -u "$WORKROOT/mount"; fi
    if kill -0 "$mount_pid" 2>/dev/null; then kill "$mount_pid"; fi
    wait "$mount_pid" || true
}
trap cleanup_mount EXIT
for _ in $(seq 1 50); do
    if mountpoint -q "$WORKROOT/mount"; then break; fi
    kill -0 "$mount_pid" 2>/dev/null || { cat "$WORKROOT/logs/fuse.log"; exit 1; }
    sleep 0.2
done
mountpoint -q "$WORKROOT/mount"
python3 - <<'PY'
import os, subprocess
from pathlib import Path
root=Path(os.environ["WORKROOT"])
mp=root/"mount"
b=os.environ["BIN"]
a=(root/"version-a.bin").read_bytes()
with open(mp/"sample.bin","rb",buffering=0) as f:
    assert f.read(17)==a[:17]
    subprocess.check_call([b,"edit",os.environ["C"]])
    assert (mp/"sample.bin").read_bytes()==(root/"version-b.bin").read_bytes()
    assert (mp/"many/nested/value").read_bytes()==(root/"nested.expected").read_bytes()
    assert len(list((mp/"many").iterdir()))==1001
    assert f.read()==a[17:], "old handle lost pinned generation"
    try:
        (mp/"write-should-fail").write_bytes(b"no")
    except OSError:
        pass
    else:
        raise AssertionError("read-only mount accepted write")
PY
assert_control_only
echo "FUSE_PASS: read-only POSIX projection, live root switch, nested directory listing and old open handle preserved."
