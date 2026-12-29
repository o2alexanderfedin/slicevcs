#!/usr/bin/env bash
# Same prepared A/B trees in native SliceVCS and ordinary Git worktrees.
# Real, fresh readonly mounts; no rebuild during replay.
set -euo pipefail
umask 022
: "${BIN:?exact SliceVCS binary}" "${WORKROOT:?isolated scratch}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
root="$WORKROOT/whole-workspace"
mkdir -p "$JJ_CONFIG_DIR"
mkdir "$root"
cd "$root"
mkdir -p A/{src,vendor,inputs,bin,build}
cat > A/src/app.c <<'C'
#include <stdio.h>
#include "lib.h"
#ifndef REV
#error REV missing
#endif
int main(void) {
    int x = -1;
    FILE *f = fopen("inputs/config.txt", "r");
    if (!f || fscanf(f, "%d", &x) != 1) return 99;
    fclose(f);
    int y = transform(x);
    printf("revision=%s result=%d\n", REV, y);
    return y == 42 ? 0 : 17;
}
C
cat > A/vendor/lib.h <<'C'
static inline int transform(int x) { return 2*x; }
C
(cd A && sha256sum vendor/lib.h > vendor/LOCK)
cat > A/build.sh <<'SH'
#!/bin/sh
set -eu
(cd . && sha256sum -c vendor/LOCK)
cc -O2 -static -Ivendor "-DREV=\"$(cat inputs/revision.txt)\"" -o bin/app src/app.c
SH
chmod +x A/build.sh
printf 'bin/\nbuild/\n' > A/.gitignore
printf '20\n' > A/inputs/config.txt
printf 'A\n' > A/inputs/revision.txt
ln -s src/app.c A/current
python3 - <<'PY'
import random
from pathlib import Path
p=Path("A/build/generated.bin")
p.write_bytes(random.Random(2764).randbytes(8*1024*1024))
(p.parent/"duplicate.bin").write_bytes(p.read_bytes())
PY
cp -a A B
printf '21\n' > B/inputs/config.txt
printf 'B\n' > B/inputs/revision.txt
python3 - <<'PY'
from pathlib import Path
p=Path("B/build/generated.bin")
b=bytearray(p.read_bytes())
b[100000:100008]=b"modified"
p.write_bytes(b)
PY
# Compile exactly once per fixture before either VCS captures the trees.
# No compilation or network during playback. A static executable has no
# external dynamic loader dependency; Linux kernel/architecture still apply.
for rev in A B; do
  (cd "$rev" && ./build.sh)
  file "$rev/bin/app" | grep -E 'ELF.*statically linked'
  test -x "$rev/bin/app"
done
# A/B are built rapidly and copied with cp -a. On a filesystem whose
# timestamp precision is coarse, byte-changed same-size files can retain the
# same stat tuple and Git may incorrectly reuse an indexed object. Explicitly
# distinguish fixture mtimes on the four changed files before capture (and
# outside all timed regions). This is neither a product optimization nor a
# performance advantage; assert the baseline Git commit bytes independently.
for path in inputs/config.txt inputs/revision.txt bin/app build/generated.bin; do
  touch -m -d @1700000000 "A/$path"
  touch -m -d @1700000002 "B/$path"
  test "$(stat -c %Y "A/$path")" != "$(stat -c %Y "B/$path")"
done
# Store baseline SHA/mode/symlink manifest outside either workspace.
manifest() {
  python3 - "$1" "${2:-actual}" <<'PY'
import hashlib, os, stat, sys
from pathlib import Path
root=Path(sys.argv[1])
profile=sys.argv[2]
for p in sorted(root.rglob("*")):
    n=p.relative_to(root).as_posix()
    if n.split("/")[0] in (".git",".jj"): continue
    s=p.lstat()
    if stat.S_ISLNK(s.st_mode):
        print("link",n,os.readlink(p))
    elif stat.S_ISREG(s.st_mode):
        mode=stat.S_IMODE(s.st_mode)
        if profile=="expected-projection":
            # Jujutsu stores the executable bit; read-only FUSE deliberately
            # exposes 0444 or 0555. Assert the original fixture is canonical.
            assert mode in (0o644,0o755), (n,mode)
            mode &= ~0o222
        print("file",n,oct(mode),s.st_size,hashlib.file_digest(p.open("rb"),"sha256").hexdigest())
    elif stat.S_ISDIR(s.st_mode):
        print("dir",n)
    else: raise RuntimeError(n)
PY
}
for rev in A B; do
  manifest "$rev" > "$rev.manifest"
  manifest "$rev" expected-projection > "$rev.projected.manifest"
done
# Prove the test can run in a fresh network namespace on this runner before
# storing a result. A blocked namespace is a qualification failure.
unshare -n -- true
now() { python3 -c 'import time;print(time.monotonic_ns())'; }
report_time() { python3 - "$1" "$2" "$3" <<'PY'
import sys
print(f"{sys.argv[1]}={(int(sys.argv[3])-int(sys.argv[2]))/1e9:.6f}s")
PY
}
replay() {
  local path=$1 rev=$2 label=$3 expect rc start end actual expected_manifest
  case "$rev" in A) expect=17;actual=40;; B) expect=0;actual=42;; *) return 1;;esac
  test -x "$path/bin/app"
  start=$(now)
  # The binary reads the mounted/pinned input in a new process, with no
  # compiler on PATH and a fresh network namespace. Capture status safely.
  set +e
  (cd "$path" && unshare -n -- env -i PATH=/nonexistent ./bin/app) > "$root/$label.stdout" 2> "$root/$label.stderr"
  rc=$?
  set -e
  end=$(now)
  test "$rc" = "$expect"
  test ! -s "$root/$label.stderr"
  printf 'revision=%s result=%s\n' "$rev" "$actual" | cmp - "$root/$label.stdout" || { cat "$root/$label.stdout" >&2; echo "Replay mismatch: $label expected revision=$rev result=$actual" >&2; return 1; }
  manifest "$path" > "$root/$label.manifest"
  case "$label" in NATIVE_*) expected_manifest="$root/$rev.projected.manifest";; GIT_*) expected_manifest="$root/$rev.manifest";; *) return 1;; esac
  diff -u "$expected_manifest" "$root/$label.manifest"
  report_time "${label}_REPLAY_WALL" "$start" "$end"
  printf '%s revision=%s exit=%s binary=%s input=%s\n' "$label" "$rev" "$rc" "$(sha256sum "$path/bin/app" | cut -d' ' -f1)" "$(sha256sum "$path/inputs/config.txt" | cut -d' ' -f1)"
}
mkdir native
(cd native && "$BIN" init-slice)
test ! -e native/.git
git init -q -b main gitrepo
git -C gitrepo config user.name SliceVCS-Fixture
git -C gitrepo config user.email slicevcs-test@example.invalid
declare -A NATIVE GIT
for rev in A B;do
  cp -a "$rev/." native/
  cp -a "$rev/." gitrepo/
  start=$(now)
  (cd native && "$BIN" file track --include-ignored bin/app build/generated.bin build/duplicate.bin && "$BIN" commit -m "snapshot-$rev")
  end=$(now)
  report_time "NATIVE_${rev}_CAPTURE" "$start" "$end"
  NATIVE[$rev]=$(cd native && "$BIN" log -r '@-' --no-graph -T commit_id)
  [[ "${NATIVE[$rev]}" =~ ^[0-9a-f]{128}$ ]]
  start=$(now)
  git -C gitrepo add -f .
  git -C gitrepo commit -qm "snapshot-$rev"
  end=$(now)
  report_time "GIT_${rev}_CAPTURE" "$start" "$end"
  GIT[$rev]=$(git -C gitrepo rev-parse HEAD)
  # Independently reject any stale-index commit BEFORE replay or comparing
  # physical allocation. These checks are deliberately outside capture timing.
  for path in inputs/config.txt inputs/revision.txt bin/app build/generated.bin build/duplicate.bin vendor/lib.h vendor/LOCK src/app.c build.sh; do
    git -C gitrepo show "${GIT[$rev]}:$path" | cmp - "$rev/$path" || { echo "Git baseline capture mismatch: $rev $path" >&2; exit 1; }
  done
done
test "${NATIVE[A]}" != "${NATIVE[B]}"
test "${GIT[A]}" != "${GIT[B]}"
# Record metadata/store bytes separately from the current materialized copy.
du -s -B1 native/.jj gitrepo/.git
du -sb native/.jj gitrepo/.git
git -C gitrepo gc --quiet
du -s -B1 gitrepo/.git
du -sb gitrepo/.git
test -c /dev/fuse
command -v fusermount3 >/dev/null
p=; m="$root/mount"
cleanup() {
  if mountpoint -q "$m"; then fusermount3 -u "$m"; fi
  if [[ -n "$p" ]];then kill "$p" 2>/dev/null || true;wait "$p" 2>/dev/null || true;fi
}
trap cleanup EXIT
mkdir "$m"
# Native version A/B/A, always a new mount, no worktree checkout.
i=0
for rev in A B A;do
  i=$((i+1)); label="NATIVE_${i}"
  start=$(now)
  (cd native && exec "$BIN" mount-revision "${NATIVE[$rev]}" "$m") > "$label.mount.log" 2>&1 &
  p=$!
  for _ in $(seq 1 100);do mountpoint -q "$m" && break;kill -0 "$p" 2>/dev/null || { cat "$label.mount.log";exit 1; };sleep .05;done
  mountpoint -q "$m"
  findmnt --mountpoint "$m" -n -o FSTYPE | grep -E '^fuse(\.|$)'
  findmnt --mountpoint "$m" -n -o OPTIONS | grep -Eq '(^|,)ro(,|$)'
  end=$(now)
  report_time "${label}_MOUNT_READY" "$start" "$end"
  replay "$m" "$rev" "$label"
  cleanup;p=
  ! mountpoint -q "$m"
done
# Ordinary Git shared worktrees on the same local storage; materialization is
# recorded separately from replay. No claim that one arm has cold OS caches.
i=0
for rev in A B A;do
  i=$((i+1));label="GIT_${i}";path="$root/git-worktree-$i"
  start=$(now)
  git -C gitrepo worktree add -q --detach "$path" "${GIT[$rev]}"
  end=$(now)
  report_time "${label}_CHECKOUT_READY" "$start" "$end"
  du -s -B1 "$path"
  replay "$path" "$rev" "$label"
  git -C gitrepo worktree remove "$path"
done
# No checkout-based or projected run may change the two source trees.
cmp A.projected.manifest NATIVE_1.manifest
cmp A.projected.manifest NATIVE_3.manifest
cmp B.projected.manifest NATIVE_2.manifest
cmp A.manifest GIT_1.manifest
cmp A.manifest GIT_3.manifest
cmp B.manifest GIT_2.manifest
echo 'WHOLE_WORKSPACE_REPLAY_PASS native A/B/A and Git A/B/A, full manifests verified, offline fresh ELF replay'
