#!/usr/bin/env bash
# Real kernel callback qualification, never silently skip a missing FUSE device.
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
test -c /dev/fuse
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
root="$WORKROOT/fuse-write-${PACKED_TREES:-0}"
mkdir -p "$root/repo" "$root/mount" "$root/config" "$root/rejected"
export JJ_CONFIG_DIR="$root/config"
cd "$root/repo"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then extra+=(--packed-trees); fi
"$BIN" init-slice "${extra[@]}"
printf abcdef > base
printf keep > delete-me
mkdir docs
printf nested > docs/keep
"$BIN" commit -m base
BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" project-add "$root/control" --name writer --writable
"$BIN" project-add "$root/readonly" --name reader
(cd "$root/readonly"; if "$BIN" project-mount "$root/rejected" --writable; then exit 1; fi)
cd "$root/control"
"$BIN" new "$BASE"
"$BIN" project-mount "$root/mount" --writable > "$root/mount.log" 2>&1 &
mpid=$!
cleanup() {
    if mountpoint -q "$root/mount"; then fusermount3 -u "$root/mount"; fi
    if kill -0 "$mpid" 2>/dev/null; then kill "$mpid"; fi
    wait "$mpid" || true
}
trap 'status=$?; cleanup; if [ "$status" -ne 0 ]; then cat "$root/mount.log" >&2; fi; exit "$status"' EXIT
for _ in $(seq 1 100); do
    if mountpoint -q "$root/mount"; then break; fi
    kill -0 "$mpid" || { cat "$root/mount.log"; exit 1; }
    sleep 0.2
done
mountpoint -q "$root/mount"
python3 - "$root" "$BIN" <<'PY'
import errno,os,sys,subprocess
from pathlib import Path
root=Path(sys.argv[1]); binary=sys.argv[2]; m=root/"mount"
os.umask(0o022)
def fail(call,err):
    try: call()
    except OSError as e: assert e.errno in err,(e,err)
    else: raise AssertionError("unsupported or stale operation succeeded")
r=os.open(m/"base",os.O_RDONLY)
w=os.open(m/"base",os.O_RDWR)
stale=os.open(m/"base",os.O_RDWR)
try:
    assert os.pwrite(w,b"XY",2)==2
    assert os.pread(w,6,0)==b"abXYef"
    assert os.pread(r,6,0)==b"abcdef"
    fail(lambda:os.pwrite(stale,b"BAD",0),{errno.ESTALE})
    os.ftruncate(w,8)
    assert os.pread(w,8,0)==b"abXYef\0\0"
    os.ftruncate(w,4)
    assert os.pread(w,4,0)==b"abXY"
    fail(lambda:os.pwrite(w,b"too far",64*1024*1024),{errno.EFBIG})
    assert os.pread(w,4,0)==b"abXY"
    os.fsync(w)
finally:
    for fd in [w,r,stale]:os.close(fd)
assert (m/"base").read_bytes()==b"abXY"
with open(m/"base","ab",buffering=0) as f:
    f.write(b"!")
    os.fsync(f.fileno())
assert (m/"base").read_bytes()==b"abXY!"
# A fresh O_TRUNC writer must see the newly truncated root, not inherit
# a stale pre-truncate generation. Other open handles must remain pinned.
before_trunc=os.open(m/"base",os.O_RDONLY)
stale_trunc=os.open(m/"base",os.O_RDWR)
try:
    with open(m/"base","wb",buffering=0) as f:
        assert os.fstat(f.fileno()).st_size==0
        assert os.pread(before_trunc,5,0)==b"abXY!"
        fail(lambda:os.pwrite(stale_trunc,b"BAD",0),{errno.ESTALE})
        f.write(b"truncated")
        os.fsync(f.fileno())
    assert os.pread(before_trunc,5,0)==b"abXY!"
finally:
    os.close(stale_trunc)
    os.close(before_trunc)
assert (m/"base").read_bytes()==b"truncated"
fd=os.open(m/"created",os.O_CREAT|os.O_EXCL|os.O_RDWR,0o644)
try:
    os.pwrite(fd,b"binary\0data",0)
    os.fsync(fd)
finally: os.close(fd)
assert (m/"created").read_bytes()==b"binary\0data"
with open(m/"delete-me","rb",buffering=0) as f:
    os.unlink(m/"delete-me")
    assert f.read()==b"keep"
    assert not (m/"delete-me").exists()
fail(lambda:os.rename(m/"created",m/"docs"/"renamed"),{errno.ENOSYS,errno.ENOTSUP,errno.EPERM,errno.EXDEV,errno.ESTALE})
assert (m/"created").read_bytes()==b"binary\0data"
assert (m/"docs"/"keep").read_bytes()==b"nested"
assert not (m/"docs"/"renamed").exists()
# An external CLI staging operation must make an already-open writer stale.
fd=os.open(m/"base",os.O_RDWR)
try:
    (root/"external").write_bytes(b"external")
    subprocess.check_call([binary,"project-write","base",str(root/"external"),"--replace"])
    fail(lambda:os.pwrite(fd,b"lost",0),{errno.ESTALE})
    assert os.pread(fd,9,0)==b"truncated"
finally:os.close(fd)
assert (m/"base").read_bytes()==b"external"
# Fresh external data exactly once per new pack generation; existing read
# handles stay immutable even when the cached read-only inventory is refreshed.
with open(m/"base","rb",buffering=0) as anchor:
    assert anchor.read()==b"external"
    (root/"external-new").write_bytes(b"external-next-unique")
    subprocess.check_call([binary,"project-write","base",str(root/"external-new"),"--replace"])
    assert (m/"base").read_bytes()==b"external-next-unique"
    anchor.seek(0)
    assert anchor.read()==b"external"
    with open(m/"base","r+b",buffering=0) as newer:
        assert newer.write(b"E")==1
        os.fsync(newer.fileno())
    assert (m/"base").read_bytes()==b"External-next-unique"
    subprocess.check_call([binary,"project-write","base",str(root/"external"),"--replace"])
    assert (m/"base").read_bytes()==b"external"
PY
cleanup
trap - EXIT
"$BIN" project-read base > "$root/actual"
cmp "$root/external" "$root/actual"
"$BIN" project-read created > "$root/actual"
printf 'binary\0data' > "$root/expected"
cmp "$root/expected" "$root/actual"
"$BIN" commit -m mounted-edits
REV=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" file show -r "$REV" base > "$root/actual"
cmp "$root/external" "$root/actual"
"$BIN" file show -r "$REV" created > "$root/actual"
cmp "$root/expected" "$root/actual"
"$BIN" file show -r "$BASE" base > "$root/actual"
printf abcdef > "$root/expected"
cmp "$root/expected" "$root/actual"
if "$BIN" file show -r "$REV" delete-me; then exit 1; fi
echo WRITABLE_FUSE_CALLBACKS_PASS
