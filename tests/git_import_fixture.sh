#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$WORKROOT/config"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then extra+=(--packed-trees); fi
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT/import-fixture"
cd "$WORKROOT/import-fixture"
git init -q -b main source
git -C source config user.name ImportFixture
git -C source config user.email fixture@example.invalid
mkdir -p source/src source/bin source/build
cat > source/src/app.c <<'C'
#include <stdio.h>
int main(void) { puts("fixture-v1"); return 0; }
C
cat > source/build.sh <<'SH'
#!/bin/sh
set -eu
cc -O2 -o bin/app src/app.c
SH
chmod +x source/build.sh
(cd source && ./build.sh)
printf 'source v1\n' > source/src/main
ln -s src/main source/current
python3 - <<'PY'
import random
from pathlib import Path
p=Path("source/build/a.bin")
p.write_bytes(random.Random(1414).randbytes(1024*1024))
(p.parent/"copy.bin").write_bytes(p.read_bytes())
PY
printf 'build/\nbin/app\n' > source/.gitignore
git -C source add .gitignore src build.sh current
git -C source add -f build bin/app
git -C source update-index --add --cacheinfo 160000,1111111111111111111111111111111111111111,external-dependency
git -C source commit -qm 'initial workspace including ignored binaries and Gitlink'
A=$(git -C source rev-parse HEAD)
git -C source switch -qc feature
printf 'feature\n' > source/src/feature
git -C source add src/feature
git -C source commit -qm feature
B=$(git -C source rev-parse HEAD)
git -C source switch -q main
printf 'source v2\n' > source/src/main
sed -i 's/fixture-v1/fixture-v2/' source/src/app.c
(cd source && ./build.sh)
python3 - <<'PY'
from pathlib import Path
p=Path("source/build/a.bin")
b=bytearray(p.read_bytes()); b[2000:2008]=b"changed!"
p.write_bytes(b)
PY
git -C source add src
git -C source add -f build/a.bin bin/app
git -C source update-index --cacheinfo 160000,2222222222222222222222222222222222222222,external-dependency
git -C source commit -qm 'changed source and generated binaries'
git -C source merge -q --no-ff feature -m 'merge'
C=$(git -C source rev-parse HEAD)
git -C source tag -a v1 -m 'historic annotated tag' "$A"
git -C source tag -a nested -m 'nested tag' v1
git -C source update-ref refs/custom/fixture "$B"
blob=$(git -C source rev-parse "$A:build/a.bin")
git -C source update-ref refs/custom/blob "$blob"
git -C source tag -a blob-tag -m 'noncommit annotated tag' "$blob"
git clone --mirror --quiet source mirror.git
git --git-dir=mirror.git symbolic-ref refs/custom/symbolic refs/heads/main
git --git-dir=mirror.git fsck --full --no-dangling
/usr/bin/time -f 'IMPORT_WALL=%e PEAK_RSS_KB=%M' "$BIN" import-git "${extra[@]}" mirror.git imported
cd imported
test ! -e .git
if [[ "${PACKED_TREES:-0}" == 1 ]]; then
  grep -qx "version=4" .jj/repo/store/slicevcs-format
  test -s .jj/repo/store/packed-tree-index
  test -s .jj/repo/store/packed-tree-data
  test "$(find .jj/repo/store/trees -type f | wc -l)" -eq 1
fi
test ! -e .jj/repo/store/git-import-v1/INCOMPLETE
"$BIN" verify-git-import ../mirror.git
"$BIN" file show -r main src/main > ../main.actual
cmp ../main.actual ../source/src/main
"$BIN" file show -r v1 build/a.bin > ../old.actual
git --git-dir=../mirror.git cat-file blob "$blob" > ../old.expected
cmp ../old.actual ../old.expected
"$BIN" file show -r feature src/feature > ../feature.actual
cmp ../feature.actual ../source/src/feature
"$BIN" project-add ../projection
cd ../projection
# Jujutsu tags are immutable. Create a local working-copy commit with the
# exact selected historical tree, without editing the tagged revision.
"$BIN" new v1
mkdir ../mount
if [[ ! -c /dev/fuse ]] || ! command -v fusermount3 >/dev/null; then echo 'missing FUSE';exit 1;fi
"$BIN" project-mount ../mount > ../mount.log 2>&1 &
pid=$!
cleanup(){ if mountpoint -q ../mount; then fusermount3 -u ../mount;fi; kill "$pid" 2>/dev/null || true;wait "$pid" 2>/dev/null || true;}
trap cleanup EXIT
for _ in $(seq 1 100);do mountpoint -q ../mount && break;kill -0 "$pid" 2>/dev/null || { cat ../mount.log;exit 1; };sleep .2;done
mountpoint -q ../mount
cmp ../mount/build/a.bin ../old.expected
test -x ../mount/bin/app
git --git-dir=../mirror.git cat-file blob "$A:bin/app" > ../old-app.expected
cmp ../mount/bin/app ../old-app.expected
test "$(readlink ../mount/current)" = src/main
test "$(../mount/bin/app)" = fixture-v1
test -d ../mount/external-dependency
test -z "$(ls -A ../mount/external-dependency)"
"$BIN" new main
cmp ../mount/build/a.bin ../source/build/a.bin
cmp ../mount/bin/app ../source/bin/app
test "$(../mount/bin/app)" = fixture-v2
test -d ../mount/external-dependency
test -z "$(ls -A ../mount/external-dependency)"
test -x ../mount/bin/app
echo 'GIT_FIXTURE_FUSE_PASS: binary bytes, executable mode/output, symlink and historical root switch'
cd ../imported
if "$BIN" import-git ../mirror.git .;then echo 'accepted existing destination';exit 1;fi
echo 'GIT_FIXTURE_PASS: complete native Git history and fixture verification'
