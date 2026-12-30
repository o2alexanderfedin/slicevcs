#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$WORKROOT/config"
cd "$WORKROOT/workspace"
B=$("$BIN" log -r @ --no-graph -T commit_id)
A=$("$BIN" log -r '@-' --no-graph -T commit_id)
printf 'dirty, not committed\n' > dirty.txt
find .jj/repo/op_heads/heads -maxdepth 1 -type f -printf '%f\n' | sort > "$WORKROOT/ops-before.txt"
find .jj/repo/store/commits -maxdepth 1 -type f -printf '%f\n' | sort > "$WORKROOT/commits-before.txt"
mkdir "$WORKROOT/mount-fixed-a" "$WORKROOT/mount-fixed-b"
if "$BIN" mount-revision deadbeef "$WORKROOT/mount-fixed-a";then echo 'accepted abbreviated id';exit 1;fi
if "$BIN" mount-revision "$(printf '%0128d' 1)" "$WORKROOT/mount-fixed-a";then echo 'accepted absent id';exit 1;fi
pids=()
cleanup(){
  for x in a b; do if mountpoint -q "$WORKROOT/mount-fixed-$x";then fusermount3 -u "$WORKROOT/mount-fixed-$x";fi;done
  for p in "${pids[@]}";do kill "$p" 2>/dev/null || true;wait "$p" 2>/dev/null || true;done
}
trap cleanup EXIT
for id in "$A" "$B";do
  if [[ "$id" = "$A" ]]; then x=a;else x=b;fi
  "$BIN" mount-revision "$id" "$WORKROOT/mount-fixed-$x" > "$WORKROOT/logs/fixed-$x.log" 2>&1 &
  pid=$!;pids+=("$pid")
  for _ in $(seq 1 100);do
    mountpoint -q "$WORKROOT/mount-fixed-$x" && break
    kill -0 "$pid" 2>/dev/null || { cat "$WORKROOT/logs/fixed-$x.log";exit 1; };sleep .2
  done
  mountpoint -q "$WORKROOT/mount-fixed-$x"
  findmnt --mountpoint "$WORKROOT/mount-fixed-$x" -n -o FSTYPE | grep -E '^fuse(\.|$)'
done
cmp "$WORKROOT/mount-fixed-a/sample.bin" "$WORKROOT/version-a.bin"
cmp "$WORKROOT/mount-fixed-b/sample.bin" "$WORKROOT/version-b.bin"
test ! -e "$WORKROOT/mount-fixed-a/dirty.txt"
test ! -e "$WORKROOT/mount-fixed-b/dirty.txt"
test "$(cat dirty.txt)" = 'dirty, not committed'
find .jj/repo/op_heads/heads -maxdepth 1 -type f -printf '%f\n' | sort > "$WORKROOT/ops-after.txt"
find .jj/repo/store/commits -maxdepth 1 -type f -printf '%f\n' | sort > "$WORKROOT/commits-after.txt"
cmp "$WORKROOT/ops-before.txt" "$WORKROOT/ops-after.txt"
cmp "$WORKROOT/commits-before.txt" "$WORKROOT/commits-after.txt"
echo 'FIXED_REVISION_FUSE_PASS: two exact revisions concurrently mounted; dirty workspace and operation/commit identities unchanged'
