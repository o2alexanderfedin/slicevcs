#!/usr/bin/env bash
# Durable latest-tip intent observer; no native payloads or Git transport.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
root="$WORKROOT/git-mirror-observer-${PACKED_TREES:-0}"
mkdir -p "$root/config" "$root/native"
export JJ_USER=SliceVCS-Test JJ_EMAIL=test@example.invalid JJ_CONFIG_DIR="$root/config"
mode=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then mode+=(--packed-trees); fi
"$BIN" pool-init "$root/pool"
cd "$root/native"
"$BIN" init-slice "${mode[@]}" --pool "$root/pool"
outbox=.jj/repo/git-mirror-outbox-v1.json
"$BIN" mirror observe | python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="unconfigured" and d["intent"] is None and not d["sender_supported"],d'
test ! -e "$outbox"
test ! -e .jj/repo/git-mirror-policy-v1.lock
"$BIN" mirror configure "$root/mirror" --bookmark main --mode full > "$root/configured.json"
"$BIN" mirror observe | python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="blocked" and d["intent"]["native_head"] is None,d'
test ! -e "$root/mirror"
printf 'A\n' > file
"$BIN" commit -m A
A=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark create main -r "$A"
find .jj/repo/op_heads/heads -type f -printf '%f\n' | sort > "$root/operation-before"
"$BIN" mirror observe > "$root/A.json"
find .jj/repo/op_heads/heads -type f -printf '%f\n' | sort > "$root/operation-after"
cmp "$root/operation-before" "$root/operation-after"
python3 - "$root/A.json" "$A" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]));assert d["state"]=="pending" and d["intent"]["native_head"]==sys.argv[2],d
PY
test ! -e "$root/mirror"
cp "$outbox" "$root/A.intent"
"$BIN" mirror observe > "$root/duplicate.json"
cmp "$root/A.intent" "$outbox"
# Even an EXCLUSIVE pool holder must not prevent observation. This fixture
# does not bypass the lease or claim a payload front can safely do the same.
python3 - "$root/pool/lease" "$BIN" <<'PY'
import fcntl,json,subprocess,sys
with open(sys.argv[1],"r+b") as lock:
    fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
    r=subprocess.run([sys.argv[2],"mirror","observe"],check=True,capture_output=True,text=True,timeout=10)
    assert json.loads(r.stdout)["state"]=="pending",r.stdout
PY
# A live observer must not hold a pool lease while ordinary native commands
# publish commits. Finite watch gives deterministic teardown.
"$BIN" mirror watch --interval-ms 100 --observations 100 > "$root/watch.jsonl" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT
for _ in $(seq 1 100); do
  [[ -s "$root/watch.jsonl" ]] && break
  sleep .05
done
test -s "$root/watch.jsonl"
kill -0 "$pid"
printf 'B\n' > file
timeout 10 "$BIN" commit -m B
B=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark set main -r "$B"
printf 'C\n' > file
timeout 10 "$BIN" commit -m C
C=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark set main -r "$C"
kill -0 "$pid"
wait "$pid"
trap - EXIT
python3 - "$root/watch.jsonl" "$C" <<'PY'
import json,sys
rows=[json.loads(l) for l in open(sys.argv[1])]
assert len(rows)==100 and rows[-1]["state"]=="pending" and rows[-1]["intent"]["native_head"]==sys.argv[2],rows[-1]
PY
"$BIN" mirror outbox > "$root/C.json"
test ! -e "$root/mirror"
# A stopped observer's old intent must be ineligible after policy change.
"$BIN" mirror disable
"$BIN" mirror outbox | python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="disabled" and d["intent"] is None'
"$BIN" mirror observe | python3 -c 'import json,sys;assert json.load(sys.stdin)["state"]=="disabled"'
"$BIN" mirror configure "$root/other-mirror" --bookmark main --mode full > "$root/new-config.json"
"$BIN" mirror enable
"$BIN" mirror outbox | python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="superseded" and d["intent"] is None,d'
"$BIN" mirror observe > "$root/new.json"
python3 - "$root/C.json" "$root/new.json" "$root/other-mirror" "$C" <<'PY'
import json,sys
old,new=[json.load(open(p)) for p in sys.argv[1:3]]
assert new["state"]=="pending" and new["generation"]>old["generation"],new
assert new["intent"]["destination"]==sys.argv[3] and new["intent"]["native_head"]==sys.argv[4]
PY
test ! -e "$root/mirror"
test ! -e "$root/other-mirror"
"$BIN" mirror sync > "$root/manual.json"
"$BIN" mirror outbox > "$root/synced.json"
python3 - "$root/manual.json" "$root/synced.json" "$C" <<'PY'
import json,sys
m,o=[json.load(open(p)) for p in sys.argv[1:3]]
assert o["state"]=="synced" and o["intent"]["git_head"]==m["git_head"] and o["intent"]["native_head"]==sys.argv[3]
PY
# Simulate loss of the observer receipt after a successful local CAS:
# the established mirror CAS map remains; repeat sync must reconcile the OID.
cp "$root/new.json" "$root/new-observation.json"
python3 - "$root/new-observation.json" "$outbox" <<'PY'
import json,sys
with open(sys.argv[2],"w") as f:json.dump(json.load(open(sys.argv[1]))["intent"],f)
PY
"$BIN" mirror sync | python3 -c 'import json,sys;assert json.load(sys.stdin)["state"]=="unchanged"'
"$BIN" mirror outbox | python3 -c 'import json,sys;assert json.load(sys.stdin)["state"]=="synced"'
"$BIN" bookmark delete main
"$BIN" mirror observe | python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="blocked" and d["intent"]["native_head"] is None'
test ! -e "$root/mirror"
echo GIT_MIRROR_OBSERVER_PASS
