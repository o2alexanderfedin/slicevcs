#!/usr/bin/env bash
# Cross-feature integration in a single trusted-local pool. Sequential backend
# access is deliberate: concurrent pooled clients are not qualified yet.
set -euo pipefail
: "${BIN:?exact binary path}" "${WORKROOT:?isolated scratch}"
root="$WORKROOT/integration-product"
mkdir -p "$root"/{alpha,beta,config}
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$root/config"
"$BIN" pool-init "$root/pool"
(
 cd "$root/alpha"
 "$BIN" init-slice --pool "$root/pool"
 printf 'alpha-private\n' > payload
 "$BIN" commit -m alpha-base
 "$BIN" log -r '@-' --no-graph -T commit_id > "$root/a.id"
 "$BIN" project-add "$root/projection" --name writer --writable
)
(
 cd "$root/beta"
 "$BIN" init-slice --pool "$root/pool" --packed-trees
 printf 'beta-private\n' > payload
 "$BIN" commit -m beta-base
 "$BIN" log -r '@-' --no-graph -T commit_id > "$root/b.id"
)
a=$(cat "$root/a.id")
b=$(cat "$root/b.id")
test "$a" != "$b"
printf 'alpha-staged\n' > "$root/new-file"
(
 cd "$root/projection"
 "$BIN" new "$a"
 "$BIN" project-write extra "$root/new-file"
 "$BIN" project-read extra > "$root/staged-read"
 cmp "$root/new-file" "$root/staged-read"
 "$BIN" status
 "$BIN" commit -m alpha-staged
 "$BIN" log -r '@-' --no-graph -T commit_id > "$root/c.id"
)
c=$(cat "$root/c.id")
test "$c" != "$a"
test "$c" != "$b"
(
 cd "$root/alpha"
 "$BIN" ref-state release > "$root/alpha-ref.json"
 op=$(python3 -c 'import json,sys;d=json.load(open(sys.argv[1])); assert d["head"] is None; print(d["operation"])' "$root/alpha-ref.json")
 "$BIN" publish-ref release --expected-operation "$op" --expected-head absent --target "$c" --request-id alpha-release > "$root/receipt.json"
 "$BIN" ref-state release > "$root/alpha-final-ref.json"
 if "$BIN" publish-ref release --expected-operation "$op" --expected-head absent --target "$a" --request-id stale-alpha; then
   echo "Stale generation unexpectedly accepted" >&2;exit 1
 fi
 "$BIN" ref-state release > "$root/alpha-after-stale.json"
 cmp "$root/alpha-final-ref.json" "$root/alpha-after-stale.json"
 "$BIN" retention-inventory > "$root/alpha-inventory.json"
 if "$BIN" util gc; then echo "GC unexpectedly allowed" >&2;exit 1;fi
 "$BIN" retention-inventory > "$root/alpha-after-denial.json"
 cmp "$root/alpha-inventory.json" "$root/alpha-after-denial.json"
 "$BIN" --ignore-working-copy file show -r "$c" extra > "$root/published-read"
 cmp "$root/published-read" "$root/new-file"
 # The version is usable through fresh actual immutable FUSE mounts, not a
 # materialized checkout. Pooled access is sequential: while mounted the
 # exclusive store lease must reject an independent repository opener.
 test -c /dev/fuse
 mnt="$root/immutable"
 mkdir "$mnt"
 pid=""
 cleanup_mount() {
   if mountpoint -q "$mnt"; then fusermount3 -u "$mnt"; fi
   if [[ -n "$pid" ]]; then
     kill "$pid" 2>/dev/null || true
     wait "$pid" 2>/dev/null || true
   fi
 }
 trap cleanup_mount EXIT
 for revision in "$c" "$a"; do
   "$BIN" mount-revision "$revision" "$mnt" > "$root/mount-$revision.log" 2>&1 &
   pid=$!
   for _ in $(seq 1 100); do
     mountpoint -q "$mnt" && break
     kill -0 "$pid" 2>/dev/null || { cat "$root/mount-$revision.log";exit 1; }
     sleep .2
   done
   mountpoint -q "$mnt"
   findmnt --mountpoint "$mnt" -n -o FSTYPE | grep -E '^fuse(\\.|$)'
   cmp "$root/alpha/payload" "$mnt/payload"
   if [[ "$revision" = "$c" ]]; then
     cmp "$root/new-file" "$mnt/extra"
     if (cd "$root/beta"; "$BIN" ref-state release); then
       echo "Pool busy opener unexpectedly succeeded" >&2; exit 1
     fi
   else
     test ! -e "$mnt/extra"
   fi
   cleanup_mount
   pid=""
   ! mountpoint -q "$mnt"
 done
 trap - EXIT
 "$BIN" ref-state release > "$root/alpha-after-mounts.json"
 cmp "$root/alpha-final-ref.json" "$root/alpha-after-mounts.json"
)
(
 cd "$root/beta"
 "$BIN" ref-state release > "$root/beta-ref.json"
 op=$(python3 -c 'import json,sys;d=json.load(open(sys.argv[1])); assert d["head"] is None; print(d["operation"])' "$root/beta-ref.json")
 if "$BIN" publish-ref release --expected-operation "$op" --expected-head absent --target "$c" --request-id foreign; then
   echo "Foreign revision unexpectedly accepted" >&2;exit 1
 fi
 "$BIN" ref-state release > "$root/beta-final-ref.json"
 cmp "$root/beta-ref.json" "$root/beta-final-ref.json"
 "$BIN" retention-inventory > "$root/beta-inventory.json"
)
python3 - "$root" "$a" "$b" "$c" <<'PY'
import json, pathlib, sys
root=pathlib.Path(sys.argv[1]); a,b,c=sys.argv[2:]
def read(name): return json.loads((root/name).read_text())
r=read("receipt.json"); state=read("alpha-final-ref.json")
assert r["status"]=="published" and r["head"]==c
assert state=={"operation":r["operation"],"head":c}
alpha,beta=read("alpha-inventory.json"),read("beta-inventory.json")
for x in alpha,beta: assert x["complete"] and not x["gc_eligible"],x
assert a in alpha["commits"] and c in alpha["commits"] and b not in alpha["commits"]
assert b in beta["commits"] and a not in beta["commits"] and c not in beta["commits"]
print("PRODUCT_INTEGRATION_PASS: pooled v5/v6 independent DAGs, staged write, conditional ref publication, stale/foreign denied, immutable FUSE replay, retention audit and GC refusal")
PY
