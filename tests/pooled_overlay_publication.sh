#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
here=$(cd "$(dirname "$0")" && pwd)
ROOT="$WORKROOT/pooled-publication"
mkdir "$ROOT"
WORKROOT="$ROOT" bash "$here/multi_root_pool.sh"
root="$ROOT/multi-root"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$root/config"
pids=()
mount_dirs=()
cleanup(){
  for dir in "${mount_dirs[@]}"; do
    if mountpoint -q "$dir";then fusermount3 -u "$dir" || true;fi
  done
  for pid in "${pids[@]}";do kill "$pid" 2>/dev/null || true;wait "$pid" 2>/dev/null || true;done
}
trap cleanup EXIT
native(){ (cd "$root/$member";"$BIN" "$@"); }
mount_revision(){
  local revision="$1" dir="$2" log="$3"
  mkdir "$dir"
  (cd "$root/$member";exec "$BIN" mount-pooled-revision "$revision" "$dir") > "$log" 2>&1 &
  local pid=$!;pids+=("$pid");mount_dirs+=("$dir")
  for _ in $(seq 1 100);do
    mountpoint -q "$dir" && break
    kill -0 "$pid" 2>/dev/null || { cat "$log";return 1; };sleep .2
  done
  mountpoint -q "$dir"
  findmnt --mountpoint "$dir" -n -o FSTYPE | grep -E '^fuse(\.|$)'
  findmnt --mountpoint "$dir" -n -o OPTIONS | grep -E '(^|,)ro(,|$)'
}
assert_state(){
  python3 - "$1" "$2" <<'PY'
import json,sys
assert json.loads(sys.argv[1])["head"]==sys.argv[2],sys.argv
PY
}
for member in alpha beta;do
  work="$ROOT/$member";mkdir "$work"
  # Exercise both legacy-tree (v5) and packed-tree (v6) pooled storage.
  (cd "$root/$member";mkdir -p nested;printf 'base nested' > nested/file.txt;printf 'remove me' > remove.txt;"$BIN" commit -m "publication-base";"$BIN" log -r '@-' --no-graph -T commit_id > "$work/base.id")
  A=$(cat "$work/base.id")
  native bookmark create stage-target -r "$A"
  state_before=$(native ref-state stage-target)
  assert_state "$state_before" "$A"
  native overlay-init "$A" "$work/ws1" --bookmark stage-target
  native overlay-init "$A" "$work/ws2" --bookmark stage-target
  native overlay-init "$A" "$work/unbound"
  if native overlay-init "$A" "$work/wrong" --bookmark non-existent;then echo 'unknown target accepted';exit 1;fi
  printf 'first published bytes' > "$work/first"
  printf 'second stale bytes' > "$work/second"
  printf '#!/bin/sh\nprintf "published executable\\n"\n' > "$work/program"
  native overlay-put "$work/ws1" sample.bin "$work/first"
  native overlay-put "$work/ws1" nested/file.txt "$work/first"
  native overlay-put "$work/ws1" run.sh "$work/program" --executable true
  native overlay-delete "$work/ws1" remove.txt
  native overlay-put "$work/ws2" sample.bin "$work/second"
  native overlay-put "$work/unbound" sample.bin "$work/second"
  if native overlay-publish "$work/unbound" --message 'not bound' --request-id no-target;then echo 'unbound stage published';exit 1;fi
  mount_revision "$A" "$work/busy-base" "$work/busy.log"
  cmp "$work/busy-base/sample.bin" "$root/$member/sample.bin"
  # Shared staging is allowed, but exclusive publication must fail promptly.
  if (cd "$root/$member";timeout 15 "$BIN" overlay-publish "$work/ws1" --message 'busy' --request-id busy);then
    echo 'published while immutable reader alive';exit 1
  else
    test "$?" != 124
  fi
  native overlay-read "$work/ws1" sample.bin > "$work/busy-recovered"
  cmp "$work/busy-recovered" "$work/first"
  cmp "$work/busy-base/sample.bin" "$root/$member/sample.bin"
  fusermount3 -u "$work/busy-base";wait "${pids[-1]}";pids=()
  test "$(native ref-state stage-target)" = "$state_before"

  receipt=$(native overlay-publish "$work/ws1" --message 'publish first stage' --request-id publish-one)
  B=$(python3 - "$receipt" <<'PY'
import json,sys
r=json.loads(sys.argv[1]);assert r["status"]=="published";assert r["request_id"]=="publish-one";print(r["head"])
PY
)
  test "$A" != "$B"
  state_after=$(native ref-state stage-target)
  assert_state "$state_after" "$B"
  printf '%s\n' "$B" > "$work/child.id"
  # A fresh process attempts stale publication; exact operation generation
  # and bookmark target must remain unchanged, staged bytes remain readable.
  if native overlay-publish "$work/ws2" --message 'stale stage' --request-id stale-two;then
    echo 'stale publication moved bookmark';exit 1
  fi
  test "$(native ref-state stage-target)" = "$state_after"
  native overlay-read "$work/ws2" sample.bin > "$work/stale-recovered"
  cmp "$work/stale-recovered" "$work/second"
  native overlay-read "$work/ws1" sample.bin > "$work/retained"
  cmp "$work/retained" "$work/first"

  # Actual independent FUSE front opens after publishing process exited.
  mount_revision "$A" "$work/mount-a" "$work/a.log"
  mount_revision "$B" "$work/mount-b" "$work/b.log"
  cmp "$work/mount-a/sample.bin" "$root/$member/sample.bin"
  cmp "$work/mount-b/sample.bin" "$work/first"
  printf 'base nested' > "$work/base-nested"
  cmp "$work/mount-a/nested/file.txt" "$work/base-nested"
  cmp "$work/mount-b/nested/file.txt" "$work/first"
  test -f "$work/mount-a/remove.txt"
  test ! -e "$work/mount-b/remove.txt"
  test -x "$work/mount-b/run.sh"
  cmp "$work/mount-b/run.sh" "$work/program"
  test "$("$work/mount-b/run.sh")" = "published executable"
  test ! -e "$work/mount-a/run.sh"
  fusermount3 -u "$work/mount-a";fusermount3 -u "$work/mount-b"
  for pid in "${pids[@]}";do wait "$pid";done;pids=()
  # Publication was a new child; original history and local stage retained.
  parent=$(native log --ignore-working-copy -r "$B-" --no-graph -T commit_id)
  test "$parent" = "$A"
  echo "POOLED_OVERLAY_PUBLICATION_PASS member=$member base=$A child=$B"
done
