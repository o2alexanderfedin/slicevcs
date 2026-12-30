#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
here=$(cd "$(dirname "$0")" && pwd)
ROOT="$WORKROOT/pooled-overlay"
mkdir "$ROOT"
WORKROOT="$ROOT" bash "$here/multi_root_pool.sh"
root="$ROOT/multi-root"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$root/config"
A=$(cat "$root/alpha.id")
mkdir "$ROOT/mount"
pid=
cleanup(){
  if mountpoint -q "$ROOT/mount";then fusermount3 -u "$ROOT/mount" || true;fi
  if [[ -n "$pid" ]];then kill "$pid" 2>/dev/null || true;wait "$pid" 2>/dev/null || true;fi
}
trap cleanup EXIT
snapshot(){
  find "$root/pool" "$root/alpha/.jj/repo" "$root/beta/.jj/repo" -type f -print0 |
    sort -z | xargs -0 sha256sum
}
snapshot > "$ROOT/before.sha256"
(cd "$root/alpha";exec "$BIN" mount-pooled-revision "$A" "$ROOT/mount") > "$ROOT/mount.log" 2>&1 &
pid=$!
for _ in $(seq 1 100);do
  mountpoint -q "$ROOT/mount" && break
  kill -0 "$pid" 2>/dev/null || { cat "$ROOT/mount.log";exit 1; };sleep .2
done
mountpoint -q "$ROOT/mount"
findmnt --mountpoint "$ROOT/mount" -n -o OPTIONS | grep -E '(^|,)ro(,|$)'
alpha(){ (cd "$root/alpha";"$BIN" "$@"); }
alpha overlay-init "$A" "$ROOT/ws1"
alpha overlay-init "$A" "$ROOT/ws2"
if alpha overlay-init "$A" "$root/beta/staging";then echo "staging nested in another member accepted";exit 1;fi
if (cd "$root/beta";"$BIN" overlay-read "$ROOT/ws1" sample.bin);then echo "foreign member opened overlay";exit 1;fi
alpha overlay-read "$ROOT/ws1" sample.bin > "$ROOT/base"
cmp "$ROOT/base" "$root/fixture"
# No staging payload exists until an actual edit: no full checkout.
test -z "$(find "$ROOT/ws1/records" "$ROOT/ws2/records" -type f -print -quit)"
mkfifo "$ROOT/first.fifo" "$ROOT/second.fifo"
(cd "$root/alpha";exec timeout 30 "$BIN" overlay-put "$ROOT/ws1" sample.bin "$ROOT/first.fifo") &
p1=$!
(cd "$root/alpha";exec timeout 30 "$BIN" overlay-put "$ROOT/ws2" sample.bin "$ROOT/second.fifo") &
p2=$!
# Both commands hold their private staging locks and shared pool admission
# before opening the FIFO. Only send payloads after BOTH are ready; this
# would time out if staging took the pool-wide lifetime exclusive lease.
python3 - "$ROOT/first.fifo" "$ROOT/second.fifo" <<'PY'
import os,sys,time,errno
fds=[]
deadline=time.monotonic()+15
try:
    for name in sys.argv[1:]:
        while True:
            try:
                fds.append(os.open(name,os.O_WRONLY|os.O_NONBLOCK))
                break
            except OSError as e:
                if e.errno != errno.ENXIO or time.monotonic()>deadline:
                    raise
                time.sleep(.05)
    for fd,b in zip(fds,[b"workspace one",b"workspace two"]):
        assert os.write(fd,b)==len(b)
finally:
    for fd in fds: os.close(fd)
PY
wait "$p1";wait "$p2"
# Fresh process reads prove persistent private staging and independent views.
printf 'workspace one' > "$ROOT/expected1"
printf 'workspace two' > "$ROOT/expected2"
alpha overlay-read "$ROOT/ws1" sample.bin > "$ROOT/current1"
alpha overlay-read "$ROOT/ws2" sample.bin > "$ROOT/current2"
cmp "$ROOT/current1" "$ROOT/expected1"
cmp "$ROOT/current2" "$ROOT/expected2"
alpha overlay-read "$ROOT/ws2" sample.bin --offset 10 --length 3 > "$ROOT/range"
printf 'two' > "$ROOT/range-expected"
cmp "$ROOT/range" "$ROOT/range-expected"
alpha overlay-delete "$ROOT/ws1" sample.bin
if alpha overlay-read "$ROOT/ws1" sample.bin;then echo "deleted file visible";exit 1;fi
alpha overlay-put "$ROOT/ws1" added.txt "$ROOT/expected1" --executable true
alpha overlay-read "$ROOT/ws1" added.txt > "$ROOT/added"
cmp "$ROOT/added" "$ROOT/expected1"
if alpha overlay-read "$ROOT/ws2" added.txt;then echo "staged file leaked";exit 1;fi
if alpha overlay-put "$ROOT/ws1" ../escape "$ROOT/expected1";then echo "escaped path accepted";exit 1;fi
if alpha overlay-put "$ROOT/ws1" missing-parent/x "$ROOT/expected1";then echo "new parent accepted";exit 1;fi
cmp "$ROOT/mount/sample.bin" "$root/fixture"
test ! -e "$ROOT/mount/added.txt"
test "$(find "$ROOT/ws1/records" "$ROOT/ws2/records" -type f | wc -l)" -eq 3
snapshot > "$ROOT/during.sha256"
cmp "$ROOT/before.sha256" "$ROOT/during.sha256"
fusermount3 -u "$ROOT/mount";wait "$pid";pid=
snapshot > "$ROOT/after.sha256"
cmp "$ROOT/before.sha256" "$ROOT/after.sha256"
# Stage survives mount/read lease and process termination.
alpha overlay-read "$ROOT/ws1" added.txt > "$ROOT/restart"
cmp "$ROOT/restart" "$ROOT/expected1"
alpha overlay-read "$ROOT/ws2" sample.bin > "$ROOT/restart2"
cmp "$ROOT/restart2" "$ROOT/expected2"
echo "POOLED_OVERLAY_STAGE_PASS: two simultaneous stage writers, persistent isolated edits, shared base unchanged"
