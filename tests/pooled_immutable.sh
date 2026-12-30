#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
here=$(cd "$(dirname "$0")" && pwd)
ROOT="$WORKROOT/pooled-immutable"
mkdir "$ROOT"
WORKROOT="$ROOT" bash "$here/multi_root_pool.sh"
root="$ROOT/multi-root"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$root/config"
A=$(cat "$root/alpha.id")
B=$(cat "$root/beta.id")
C=$(cd "$root/alpha";"$BIN" log -r '@-' --no-graph -T commit_id)
(cd "$root/alpha";"$BIN" file show -r "$C" sample.bin > "$ROOT/alpha-new")
mkdir "$ROOT/mount-a" "$ROOT/mount-b" "$ROOT/mount-c" "$ROOT/reject"
pids=()
mounts=(a b c)
cleanup(){
  if mountpoint -q "$ROOT/reject";then fusermount3 -u "$ROOT/reject" || true;fi
  for x in "${mounts[@]}"; do
    if mountpoint -q "$ROOT/mount-$x"; then fusermount3 -u "$ROOT/mount-$x" || true; fi
  done
  for p in "${pids[@]}";do kill "$p" 2>/dev/null || true;wait "$p" 2>/dev/null || true;done
}
trap cleanup EXIT
# Both hashes exist in the shared storage, but a commit in another repository
# is not a reachable local ancestor.
if (cd "$root/alpha";timeout 15 "$BIN" mount-pooled-revision "$B" "$ROOT/reject");then
  echo "foreign commit mounted" >&2;exit 1
else
  test "$?" != 124
fi
if (cd "$root/alpha";"$BIN" mount-pooled-revision deadbeef "$ROOT/reject");then
  echo "short ID accepted" >&2;exit 1
fi
if (cd "$root/alpha";"$BIN" mount-pooled-revision --max-commits 0 "$A" "$ROOT/reject");then
  echo "zero reachability budget accepted" >&2;exit 1
fi
snapshot() {
  find "$root/pool" "$root/alpha/.jj/repo" "$root/beta/.jj/repo" -type f -print0 |
    sort -z | xargs -0 sha256sum
}
snapshot > "$ROOT/before.sha256"
start_mount(){
  local member="$1" id="$2" label="$3"
  (cd "$root/$member";exec "$BIN" mount-pooled-revision "$id" "$ROOT/mount-$label") > "$ROOT/$label.log" 2>&1 &
  local pid=$!;pids+=("$pid")
  for _ in $(seq 1 100);do
    mountpoint -q "$ROOT/mount-$label" && break
    kill -0 "$pid" 2>/dev/null || { cat "$ROOT/$label.log";return 1; };sleep .2
  done
  mountpoint -q "$ROOT/mount-$label"
  findmnt --mountpoint "$ROOT/mount-$label" -n -o FSTYPE | grep -E '^fuse(\.|$)'
  findmnt --mountpoint "$ROOT/mount-$label" -n -o OPTIONS | grep -E '(^|,)ro(,|$)'
}
start_mount alpha "$A" a
start_mount beta "$B" b
start_mount alpha "$C" c
# All three independently opened, including separate roots and revisions.
for x in "${mounts[@]}";do mountpoint -q "$ROOT/mount-$x";done
cmp "$ROOT/mount-a/sample.bin" "$root/fixture"
cmp "$ROOT/mount-b/sample.bin" "$root/fixture"
cmp "$ROOT/mount-c/sample.bin" "$ROOT/alpha-new"
if printf 'bad' > "$ROOT/mount-a/sample.bin";then
  echo "immutable mount writable" >&2;exit 1
fi
# Ordinary commands use exclusive pool admission. They cannot interfere with
# even one remaining mounted reader, and must fail rather than indefinitely wait.
check_writer_blocked(){
  local member="$1" rc
  if (cd "$root/$member";timeout 10 "$BIN" log);then
    echo "ordinary backend opened during immutable reader" >&2;exit 1
  else
    rc=$?;test "$rc" != 124
  fi
}
check_writer_blocked alpha;check_writer_blocked beta
snapshot > "$ROOT/during.sha256"
cmp "$ROOT/before.sha256" "$ROOT/during.sha256"
for x in a b;do fusermount3 -u "$ROOT/mount-$x";done
wait "${pids[0]}";wait "${pids[1]}"
check_writer_blocked beta
fusermount3 -u "$ROOT/mount-c";wait "${pids[2]}"
pids=()
snapshot > "$ROOT/after.sha256"
cmp "$ROOT/before.sha256" "$ROOT/after.sha256"
# Exclusive admission recovers once all shared reader lifetimes end.
(cd "$root/alpha";printf 'post-read' > another.txt;"$BIN" commit -m post-read)
(cd "$root/beta";"$BIN" file show -r "$B" sample.bin > "$ROOT/beta-after")
cmp "$ROOT/beta-after" "$root/fixture"
echo "POOLED_IMMUTABLE_FUSE_PASS: three shared mounts, exact bytes, no metadata/pool changes, writer refused then admitted"
