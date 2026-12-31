#!/usr/bin/env bash
# Actual pinned payload stream, stalled by a full pipe, while native commit
# and bookmark publication proceed. No FUSE, remote, or live user data.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
# Explicit fixture choice only: a hosted scratch directory can be overlayfs.
# Run the small pin fixture on kernel-local tmpfs in that case. Production
# pinning never falls back to another source filesystem.
case "$(stat -f -c %t "$WORKROOT")" in
  ef53|58465342|9123683e|2fc12fc1|f2f52010|1021994) base="$WORKROOT/git-mirror-pin-${PACKED_TREES:-0}" ;;
  *) base=$(mktemp -d /dev/shm/slicevcs-pin-fixture-XXXXXXXX)
     trap 'rm -rf -- "$base"' EXIT ;;
esac
mkdir -p "$base/config"
echo "PACK_PIN_FIXTURE_FS $(stat -f -c %T "$base")"
export JJ_USER=SliceVCS-Test JJ_EMAIL=test@example.invalid JJ_CONFIG_DIR="$base/config"
mode=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then mode+=(--packed-trees); fi
for pooled in 0 1; do
  root="$base/$pooled"
  mkdir -p "$root/native"
  flags=()
  if [[ "$pooled" == 1 ]]; then
    "$BIN" pool-init "$root/pool"
    flags=(--pool "$root/pool")
  fi
  cd "$root/native"
  "$BIN" init-slice "${mode[@]}" "${flags[@]}"
  python3 - "$BIN" "$root" "$pooled" <<'PY'
import array,fcntl,json,os,pathlib,select,subprocess,sys,termios,time
binary,root,pooled=sys.argv[1:]
root=pathlib.Path(root)
active=(root/"pool" if pooled=="1" else pathlib.Path(".jj/repo/store"))/".slicevcs-mirror-pack-pin-v1/active"
a=bytes(range(256))*8192
b=bytes(reversed(range(256)))*8192
target=pathlib.Path("payload")
def call(*args):
    return subprocess.run([binary,*args],check=True,capture_output=True,timeout=15).stdout
def state():
    return json.loads(call("ref-state","main"))
def put(data,label):
    target.write_bytes(data)
    # Pinned JJ intentionally excludes new files beyond its default snapshot
    # max-new-file-size. Explicitly track this 2 MiB fixture, then independently
    # verify the committed bytes before attempting the pin.
    call("file","track","--include-ignored","payload")
    call("commit","-m",label)
    nid=call("log","-r","@-","--no-graph","-T","commit_id").decode()
    assert call("file","show","-r",nid,"payload")==data,"fixture commit did not contain intended bytes"
    return nid
def launch(s):
    proc=subprocess.Popen([binary,"mirror","pin-read","--bookmark","main","--expected-operation",s["operation"],"--expected-head",s["head"],"payload"],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    ready,_,_=select.select([proc.stdout],[],[],15)
    assert ready, "pinned stream did not arrive"
    first=os.read(proc.stdout.fileno(),1)
    assert first, (proc.poll(),proc.stderr.read().decode())
    assert active.is_dir(),"private pin disappeared before payload was streamed"
    # Deterministic full-pipe barrier: payload exceeds pipe capacity and no
    # more bytes are consumed until the native writer has published.
    fd=proc.stdout.fileno()
    until=time.monotonic()+15
    while True:
        capacity=fcntl.fcntl(fd,fcntl.F_GETPIPE_SZ)
        queued=array.array("i",[0])
        fcntl.ioctl(fd,termios.FIONREAD,queued,True)
        assert len(a)>capacity+1,"fixture payload must exceed actual pipe capacity"
        assert proc.poll() is None,"reader exited before stalled-pipe barrier"
        if queued[0]>=capacity-1:break
        assert time.monotonic()<until,(queued[0],capacity,"reader never filled pipe")
        time.sleep(.01)
    return proc,first
A=put(a,"A")
call("bookmark","create","main","-r",A)
s=state()
assert s["head"]==A
proc,first=launch(s)
try:
    # Reader is still alive: remaining payload exceeds pipe capacity.
    assert proc.poll() is None
    # One pin per local depot. Another read cannot silently acquire a second.
    dup=subprocess.run([binary,"mirror","pin-read","--bookmark","main","--expected-operation",s["operation"],"--expected-head",s["head"],"payload"],capture_output=True,timeout=15)
    assert dup.returncode!=0 and b"already active" in dup.stderr,dup.stderr
    # Actual independent writer and published bookmark advance, not a mocked lock.
    B=put(b,"B")
    call("bookmark","set","main","-r",B)
    now=state()
    assert now["head"]==B and now["operation"]!=s["operation"]
    assert proc.poll() is None,"reader not stalled during native publication"
    rest,err=proc.communicate(timeout=15)
    assert proc.returncode==0,(proc.returncode,err)
    assert first+rest==a,"old immutable payload corrupted or switched to new head"
finally:
    if proc.poll() is None:proc.kill();proc.wait(timeout=10)
assert not active.exists(),"cleanly finished pin not removed"
# Kill a live read after pin capture to exercise process-crash owned cleanup.
proc,first=launch(now)
proc.kill();proc.wait(timeout=10)
assert active.exists(),"expected abrupt process exit to leave owned scratch"
out=call("mirror","pin-read","--bookmark","main","--expected-operation",now["operation"],"--expected-head",now["head"],"payload")
assert out==b,"recovered pin must read exact current payload"
assert not active.exists()
old=subprocess.run([binary,"mirror","pin-read","--bookmark","main","--expected-operation",s["operation"],"--expected-head",s["head"],"payload"],capture_output=True,timeout=15)
assert old.returncode!=0 and not old.stdout,"stale operation unexpectedly read"
assert state()==now,"pin read modified the native operation"
print("GIT_MIRROR_PIN_PASS pooled="+pooled)
PY
done
