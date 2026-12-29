#!/usr/bin/env bash
# Trusted local fixture. No FUSE or destructive collection is invoked successfully.
set -euo pipefail
umask 022
: "${BIN:?exact SliceVCS binary}" "${WORKROOT:?isolated scratch}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/retention-config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT/retention"
for version in v1 v4; do
  fixture="$WORKROOT/retention/$version"
  mkdir "$fixture"
  (
    cd "$fixture"
    extra=()
    if [[ "$version" = v4 ]]; then extra+=(--packed-trees); fi
    "$BIN" init-slice "${extra[@]}"
    # A unique file and its duplicate disappear after A; ancestry/old operation
    # views must retain the data even though no current bookmark names it.
    python3 - <<'PY'
from pathlib import Path
import random
raw=random.Random(623).randbytes(1024*1024)
Path("old").write_bytes(raw);Path("duplicate").write_bytes(raw)
PY
    printf 'one\n' > latest
    ln -s old historic-link
    "$BIN" commit -m A
    a=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" retention-inventory > ../"$version"-A.json
    rm old duplicate historic-link
    printf 'two\n' > latest
    "$BIN" commit -m B
    b=$("$BIN" log -r '@-' --no-graph -T commit_id)
    printf 'three\n' > latest
    "$BIN" commit -m C
    c=$("$BIN" log -r '@-' --no-graph -T commit_id)
    # Produce a real sibling operation at the parent of the published head.
    # Upstream's explicit --at-op command does not auto-reconcile it.
    "$BIN" describe --at-op=@- -m divergent
    printf 'uncommitted, not an inventory root\n' > dirty
    state() {
      sha256sum dirty latest
      find .jj/repo/op_heads/heads .jj/repo/op_store/operations .jj/repo/op_store/views \
        .jj/repo/store/commits .jj/repo/store/symlinks .jj/repo/store/slice-chunks/pack \
        -type f -print0 | sort -z | xargs -0 -r sha256sum
    }
    state > ../"$version".before
    "$BIN" retention-inventory > ../"$version"-inventory.json
    "$BIN" retention-inventory > ../"$version"-repeat.json
    cmp ../"$version"-inventory.json ../"$version"-repeat.json
    if "$BIN" retention-inventory --max-objects 1 > ../"$version"-limited.json; then
      echo "object limit unexpectedly accepted"; exit 1
    fi
    if "$BIN" retention-inventory --max-verified-bytes 0 > ../"$version"-byte-limited.json; then
      echo "byte limit unexpectedly accepted"; exit 1
    fi
    test ! -s ../"$version"-limited.json
    test ! -s ../"$version"-byte-limited.json
    # The upstream util gc otherwise prunes operation objects before failing
    # in SliceBackend. Both canonical and aliased operation commands are gated.
    for args in "util gc --expire now" "operation abandon @-" "op abandon @-"; do
      if "$BIN" $args > ../"$version"-blocked.out 2> ../"$version"-blocked.err; then
        echo "destructive maintenance unexpectedly accepted: $args"; exit 1
      fi
      grep -q "Native GC and operation-history pruning are disabled" ../"$version"-blocked.err
    done
    state > ../"$version".after
    cmp ../"$version".before ../"$version".after
    A="$a" B="$b" C="$c" VERSION="$version" python3 - <<'PY'
import json,os
from pathlib import Path
v=os.environ["VERSION"]; a=json.loads(Path("../"+v+"-A.json").read_text())
d=json.loads(Path("../"+v+"-inventory.json").read_text())
for key in ("operations","views","commits","trees","files","symlinks","slice_objects"):
    assert set(a[key])<=set(d[key]),key
    assert d[key]==sorted(set(d[key])),key
assert d["schema"]=="slicevcs-retention-inventory-v1" and d["complete"] and not d["gc_eligible"]
assert len(d["operation_heads"])==2,d
assert {os.environ["A"],os.environ["B"],os.environ["C"]}<=set(d["commits"])
assert len(d["symlinks"])==1,d
assert d["distinct_chunk_bytes_verified"]>=1048576,d
assert d["typed_objects"]==sum(len(d[k]) for k in
    ("operations","views","commits","trees","files","symlinks","external_gitlinks","slice_objects"))
print("RETAINED",v,len(d["commits"]),len(d["slice_objects"]),d["distinct_chunk_bytes_verified"])
PY
    # Use a parseable but hash-mismatching historical symlink, not just a
    # missing path. Only the isolated fixture is modified; restore it afterward.
    linkid=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["symlinks"][0])' ../"$version"-inventory.json)
    linkpath=".jj/repo/store/symlinks/$linkid"
    cp "$linkpath" ../"$version"-link.saved
    printf 'different valid UTF-8 target' > "$linkpath"
    if "$BIN" retention-inventory > ../"$version"-corrupt.json 2> ../"$version"-corrupt.err; then
      echo "corruption unexpectedly accepted"; exit 1
    fi
    test ! -s ../"$version"-corrupt.json
    grep -q "content hash mismatch" ../"$version"-corrupt.err
    cp ../"$version"-link.saved "$linkpath"
    # Missing older native commit must fail even when it isn't in the current
    # working copy. Restore exact bytes before reopening.
    commitpath=".jj/repo/store/commits/$a"
    cp "$commitpath" ../"$version"-commit.saved
    rm "$commitpath"
    if "$BIN" retention-inventory > ../"$version"-missing.json; then
      echo "missing history unexpectedly accepted"; exit 1
    fi
    test ! -s ../"$version"-missing.json
    cp ../"$version"-commit.saved "$commitpath"
    "$BIN" retention-inventory > ../"$version"-restored.json
    cmp ../"$version"-inventory.json ../"$version"-restored.json
    state > ../"$version".restored
    cmp ../"$version".before ../"$version".restored
  )
done
# Native import preserves external Gitlinks, which are not native commit
# objects and must not be mistaken for missing commits during retention.
(
  cd "$WORKROOT/retention"
  git init -q -b main gitlinks-source
  git -C gitlinks-source config user.name RetentionFixture
  git -C gitlinks-source config user.email fixture@example.invalid
  printf 'fixture\n' > gitlinks-source/f
  git -C gitlinks-source add f
  git -C gitlinks-source update-index --add --cacheinfo 160000,1111111111111111111111111111111111111111,external
  git -C gitlinks-source commit -qm 'gitlink fixture'
  git clone --mirror --quiet gitlinks-source gitlinks.git
  "$BIN" import-git --packed-trees gitlinks.git gitlinks-native
  cd gitlinks-native
  "$BIN" retention-inventory > ../gitlinks-inventory.json
  python3 - <<'PY'
import json
d=json.load(open("../gitlinks-inventory.json"))
assert d["external_gitlinks"]==["1"*40] and d["complete"] and not d["gc_eligible"],d
assert ("1"*40) not in d["commits"]
PY
)
echo 'RETENTION_INVENTORY_PASS older versions, divergent operations, v1/v4, corruption and pruning refusal; no history mutation'
