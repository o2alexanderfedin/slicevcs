#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?exact binary path}" "${WORKROOT:?isolated scratch}"
ROOT="$WORKROOT/multi-root"
mkdir "$ROOT"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$ROOT/config"
mkdir "$JJ_CONFIG_DIR" "$ROOT/alpha" "$ROOT/beta" "$ROOT/standalone-a" "$ROOT/standalone-b"
"$BIN" pool-init "$ROOT/pool"
POOL="$ROOT/pool"
# Initial content is deliberately incompressible to distinguish physical reuse
# from compression or duplicate path names.
python3 - "$ROOT/fixture" <<'PY'
import random,sys
from pathlib import Path
Path(sys.argv[1]).write_bytes(random.Random(1471).randbytes(4*1024*1024))
PY
du_bytes() { du -sb "$1" | cut -f1; }
for spec in alpha beta standalone-a standalone-b; do
  (
    cd "$ROOT/$spec"
    case "$spec" in
      alpha) "$BIN" init-slice --pool "$POOL";;
      beta) "$BIN" init-slice --pool "$POOL" --packed-trees;;
      *) "$BIN" init-slice;;
    esac
    "$BIN" config set --repo snapshot.max-new-file-size 4194304
  )
done
before=$(du_bytes "$POOL/slice-chunks")
capture() {
  local name="$1" revision="$2"
  (
    cd "$ROOT/$name"
    cp "$ROOT/fixture" sample.bin
    "$BIN" commit -m "$revision"
    "$BIN" log -r '@-' --no-graph -T commit_id > "$ROOT/$name.id"
    "$BIN" file show -r "$(cat "$ROOT/$name.id")" sample.bin > "$ROOT/$name.recovered"
    cmp "$ROOT/fixture" "$ROOT/$name.recovered"
  )
}
capture alpha alpha-initial
after_first=$(du_bytes "$POOL/slice-chunks")
capture beta beta-independent
after_two=$(du_bytes "$POOL/slice-chunks")
capture standalone-a standalone-a
capture standalone-b standalone-b
a=$(cat "$ROOT/alpha.id");b=$(cat "$ROOT/beta.id")
test "$a" != "$b"
test "$((after_first-before))" -gt 3145728
# The second all-identical payload must not consume another multi-MiB pack.
# Small engine index and lease overhead may remain; log exact bytes.
test "$((after_two-after_first))" -lt 1048576
standalone=$(( $(du_bytes "$ROOT/standalone-a/.jj/repo/store/slice-chunks") + $(du_bytes "$ROOT/standalone-b/.jj/repo/store/slice-chunks") ))
test "$after_two" -lt "$standalone"
for name in alpha beta; do
  test ! -e "$ROOT/$name/.jj/repo/store/slice-chunks"
  test -f "$ROOT/$name/.jj/repo/store/slicevcs-pool-link"
  test -z "$(find "$ROOT/$name/.jj/repo/store/files" -type f -print -quit)"
done
grep -qx 'version=5' "$ROOT/alpha/.jj/repo/store/slicevcs-format"
grep -qx 'version=6' "$ROOT/beta/.jj/repo/store/slicevcs-format"
python3 - "$ROOT" <<'PY'
import json,sys
from pathlib import Path
root=Path(sys.argv[1]);pool=root/"pool"
left,right=(json.loads((root/name/".jj/repo/store/slicevcs-pool-link").read_text()) for name in ("alpha","beta"))
assert left["pool_id"]==right["pool_id"]
assert left["repo_id"]!=right["repo_id"]
assert left["store"]!=right["store"]
assert all(json.loads((pool/"members"/link["repo_id"]).read_text())==link for link in (left,right))
PY
# Same bytes are not a shared commit graph.
if (cd "$ROOT/beta"; "$BIN" file show -r "$a" sample.bin); then
  echo "Unexpected access to foreign commit ID" >&2; exit 1
fi
if (cd "$ROOT/alpha"; "$BIN" file show -r "$b" sample.bin); then
  echo "Unexpected access to foreign commit ID" >&2; exit 1
fi
# Change alpha independently; beta and alpha's historical snapshot remain valid.
(
 cd "$ROOT/alpha"
 printf 'alpha v2' > sample.bin
 "$BIN" commit -m alpha-second
 "$BIN" file show -r "$a" sample.bin > "$ROOT/alpha-history"
 cmp "$ROOT/fixture" "$ROOT/alpha-history"
)
(cd "$ROOT/beta"; "$BIN" file show -r "$b" sample.bin > "$ROOT/beta-history")
cmp "$ROOT/fixture" "$ROOT/beta-history"
# Missing pool is a hard error, never silently falls back to local storage.
mv "$POOL" "$ROOT/pool-offline"
if (cd "$ROOT/beta"; "$BIN" log); then echo "Opened missing pool" >&2;exit 1;fi
test ! -e "$ROOT/beta/.jj/repo/store/slice-chunks"
mv "$ROOT/pool-offline" "$POOL"
(cd "$ROOT/beta"; "$BIN" file show -r "$b" sample.bin > "$ROOT/beta-restored")
cmp "$ROOT/fixture" "$ROOT/beta-restored"
printf 'POOL_DEDUP_BYTES before=%s after_first=%s after_two=%s standalone_two=%s\n' "$before" "$after_first" "$after_two" "$standalone"
echo "MULTIROOT_POOL_PASS"
