#!/usr/bin/env bash
# Real editor-style save / immutable replay qualification; run on Linux FUSE.
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
test -c /dev/fuse
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
root="$WORKROOT/fuse-rename-${PACKED_TREES:-0}"
mkdir -p "$root/repo" "$root/mount" "$root/config"
export JJ_CONFIG_DIR="$root/config"
cd "$root/repo"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then extra+=(--packed-trees); fi
"$BIN" init-slice "${extra[@]}"
printf 'old A\0contents\n' > target
chmod 644 target
mkdir docs
printf nested > docs/keep
ln -s target alias
"$BIN" commit -m base
BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" project-add "$root/control" --name writer --writable
cd "$root/control"
"$BIN" new "$BASE"
mpid=
unmount() {
    local rc=0
    if mountpoint -q "$root/mount"; then fusermount3 -u "$root/mount" || rc=$?; fi
    if [[ -n "$mpid" ]]; then
        if kill -0 "$mpid" 2>/dev/null; then kill "$mpid" || true; fi
        wait "$mpid" || true
        mpid=
    fi
    return "$rc"
}
trap unmount EXIT
mount_now() {
    "$BIN" "$@" > "$root/mount.log" 2>&1 &
    mpid=$!
    for _ in $(seq 1 100); do
        if mountpoint -q "$root/mount"; then break; fi
        kill -0 "$mpid" || { cat "$root/mount.log"; return 1; }
        sleep 0.2
    done
    mountpoint -q "$root/mount"
}
# Normal legacy/v4 backends acquire the writer lease even for mount-revision;
# do not bypass that lock. Replay the old immutable revision before and after
# the writable mount; the retained FD below exercises simultaneous generation.
mount_now mount-revision "$BASE" "$root/mount"
cmp "$root/repo/target" "$root/mount/target"
test ! -x "$root/mount/target"
unmount
mount_now project-mount "$root/mount" --writable
python3 - "$root" <<'PY'
import ctypes,errno,json,os,stat,sys
from pathlib import Path
root=Path(sys.argv[1]); m=root/"mount"
state=root/"control"/".jj"/"working_copy"/"projection.json"
A=b"old A\0contents\n"; B=b"new B\0contents\n"
os.umask(0o022)
def current(): return json.loads(state.read_bytes())
def fail(call,err):
    try: call()
    except OSError as e: assert e.errno in err,(e,err)
    else: raise AssertionError("unsupported/stale rename unexpectedly succeeded")
def same_state(call,err):
    before=current()
    fail(call,err)
    assert current()==before, "rejected rename changed projection"
assert (m/"target").read_bytes()==A
assert stat.S_IMODE((m/"target").stat().st_mode)==0o644
old=os.open(m/"target",os.O_RDONLY)
old_writer=os.open(m/"target",os.O_RDWR)
stale_dir=os.open(m/"docs",os.O_RDONLY|os.O_DIRECTORY)
try:
    # Temporary sibling with its own mode. Editor flushes and closes before
    # atomic replace; content and executable bit must follow the source.
    fd=os.open(m/".target.tmp",os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o755)
    with os.fdopen(fd,"wb") as f:
        f.write(B)
        f.flush()
        os.fsync(f.fileno())
    assert (m/".target.tmp").read_bytes()==B
    assert stat.S_IMODE((m/".target.tmp").stat().st_mode)==0o755
    assert (m/"target").read_bytes()==A
    # Same-directory rename via an old directory FD must not update a newer
    # root. Its inode was captured before the sibling temporary file was staged.
    same_state(lambda:os.rename("keep","renamed",src_dir_fd=stale_dir,dst_dir_fd=stale_dir),{errno.ESTALE})
    assert (m/"docs"/"keep").read_bytes()==b"nested"
    assert not (m/"docs"/"renamed").exists()
    rejected={errno.ENOTSUP,errno.ENOSYS,errno.EPERM,errno.EINVAL,errno.ENOTDIR,errno.EISDIR,errno.EXDEV,errno.ESTALE}
    same_state(lambda:os.replace(m/".target.tmp",m/"alias"),rejected)
    same_state(lambda:os.replace(m/".target.tmp",m/"docs"),rejected)
    same_state(lambda:os.replace(m/"alias",m/"target"),rejected)
    same_state(lambda:os.replace(m/".target.tmp",m/"docs"/"invalid"),rejected)
    same_state(lambda:os.replace(m/".target.tmp",m/".jj"),rejected)
    # Linux renameat2 exchange is not accepted by the limited callback.
    libc=ctypes.CDLL(None,use_errno=True)
    if hasattr(libc,"renameat2"):
        def exchange():
            if libc.renameat2(-100,os.fsencode(m/".target.tmp"),-100,os.fsencode(m/"target"),2):
                code=ctypes.get_errno()
                raise OSError(code,os.strerror(code))
        same_state(exchange,rejected)
    assert (m/".target.tmp").read_bytes()==B
    assert (m/"target").read_bytes()==A
    assert (m/"alias").is_symlink()
    source_reader=os.open(m/".target.tmp",os.O_RDONLY)
    try:
        staged=current()
        os.replace(m/".target.tmp",m/"target")
        replaced=current()
        assert replaced["tree"]==staged["tree"] and replaced["operation"]==staged["operation"]
        assert replaced["overlay"]!=staged["overlay"]
        assert not (m/".target.tmp").exists()
        assert (m/"target").read_bytes()==B
        assert stat.S_IMODE((m/"target").stat().st_mode)==0o755
        assert os.pread(old,100,0)==A and os.pread(source_reader,100,0)==B
        assert stat.S_IMODE(os.fstat(old).st_mode)==0o644
        same_state(lambda:os.pwrite(old_writer,b"bad",0),{errno.ESTALE})
        assert (m/"target").read_bytes()==B
    finally: os.close(source_reader)
finally:
    for fd in (stale_dir,old_writer,old):os.close(fd)
# A same-path rename is a validated no-op. Fresh nested siblings may rename
# without copying the rest of the directory or workspace.
before=current()
os.rename(m/"target",m/"target")
assert current()==before
os.rename(m/"docs"/"keep",m/"docs"/"renamed")
assert not (m/"docs"/"keep").exists()
assert (m/"docs"/"renamed").read_bytes()==b"nested"
assert (m/"target").read_bytes()==B
(root/"expected").write_bytes(B)
PY
unmount
"$BIN" commit -m editor-save
REV=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" file show -r "$BASE" target > "$root/actual"
cmp "$root/repo/target" "$root/actual"
"$BIN" file show -r "$REV" target > "$root/actual"
cmp "$root/expected" "$root/actual"
if "$BIN" file show -r "$REV" .target.tmp; then exit 1; fi
mount_now mount-revision "$BASE" "$root/mount"
cmp "$root/repo/target" "$root/mount/target"
test ! -x "$root/mount/target"
test -f "$root/mount/docs/keep"
test ! -e "$root/mount/docs/renamed"
unmount
mount_now mount-revision "$REV" "$root/mount"
cmp "$root/expected" "$root/mount/target"
test -x "$root/mount/target"
test ! -e "$root/mount/.target.tmp"
test ! -e "$root/mount/docs/keep"
test "$(cat "$root/mount/docs/renamed")" = nested
unmount
trap - EXIT
echo WRITABLE_FUSE_ATOMIC_RENAME_PASS
