#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?exact binary path}" "${WORKROOT:?isolated scratch}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT/workspace"
cd "$WORKROOT/workspace"
"$BIN" init-slice
test "$(cat .jj/repo/store/type)" = slicevcs-content-v1
test ! -e .git
test -f .jj/repo/store/slicevcs-format
# Permit the intentionally large binary fixture in this isolated repository only.
"$BIN" config set --repo snapshot.max-new-file-size 4194304
# Noncompressible deterministic binary, unchanged duplicate, and two versions.
python3 - <<'PY'
import random
from pathlib import Path
r=random.Random(1838)
data=r.randbytes(4*1024*1024)
Path("sample.bin").write_bytes(data)
Path("copy.bin").write_bytes(data)
PY
cp sample.bin "$WORKROOT/version-a.bin"
"$BIN" commit -m version-a
A=$("$BIN" log -r '@-' --no-graph -T 'commit_id' )
"$BIN" file show -r "$A" sample.bin > "$WORKROOT/recovered-a.bin"
cmp "$WORKROOT/version-a.bin" "$WORKROOT/recovered-a.bin"
"$BIN" file show -r "$A" copy.bin > "$WORKROOT/recovered-copy.bin"
cmp "$WORKROOT/version-a.bin" "$WORKROOT/recovered-copy.bin"
# Content is not duplicated in SimpleBackend's file store.
test -z "$(find .jj/repo/store/files -type f -print -quit)"
test -n "$(find .jj/repo/store/slice-chunks -type f -print -quit)"
du -sb .jj/repo/store/slice-chunks
python3 - <<'PY'
from pathlib import Path
p=Path("sample.bin")
data=bytearray(p.read_bytes())
data[250000:250008]=b"modified"
p.write_bytes(data)
PY
cp sample.bin "$WORKROOT/version-b.bin"
"$BIN" commit -m version-b
B=$("$BIN" log -r '@-' --no-graph -T 'commit_id')
test "$A" != "$B"
"$BIN" file show -r "$B" sample.bin > "$WORKROOT/recovered-b.bin"
cmp "$WORKROOT/version-b.bin" "$WORKROOT/recovered-b.bin"
"$BIN" file show -r "$A" sample.bin > "$WORKROOT/recovered-a-again.bin"
cmp "$WORKROOT/version-a.bin" "$WORKROOT/recovered-a-again.bin"
"$BIN" edit "$A"
cmp sample.bin "$WORKROOT/version-a.bin"
"$BIN" edit "$B"
cmp sample.bin "$WORKROOT/version-b.bin"
"$BIN" log --no-pager
sha256sum "$WORKROOT"/version-{a,b}.bin
du -sb .jj/repo/store/slice-chunks
echo "PASS: independent invocations read both versions; no Git object database; no SimpleBackend file copies. Checkout remains ordinary, not projected."
