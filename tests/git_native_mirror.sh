#!/usr/bin/env bash
# Local Git mirror: public/synthetic fixture only, no FUSE or remote.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
root="$WORKROOT/git-native-mirror-${PACKED_TREES:-0}"
mkdir -p "$root/config" "$root/native"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$root/config"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME='Original Author' GIT_AUTHOR_EMAIL=original@example.invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
export BIN
mode=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then mode+=(--packed-trees); fi
cd "$root/native"
"$BIN" init-slice "${mode[@]}"
"$BIN" mirror status | python3 -c 'import json,sys;s=json.load(sys.stdin);assert s["enabled"] and not s["configured"] and s["state"]=="unconfigured"'
"$BIN" mirror sync | python3 -c 'import json,sys;s=json.load(sys.stdin);assert s["enabled"] and not s["configured"] and s["state"]=="unconfigured"'
test ! -e .jj/repo/git-mirror-policy-v1.json
test ! -e .jj/repo/git-mirror-policy-v1.lock
"$BIN" mirror disable | python3 -c 'import json,sys;assert not json.load(sys.stdin)["enabled"]'
"$BIN" mirror sync | python3 -c 'import json,sys;assert json.load(sys.stdin)["state"]=="disabled"'
"$BIN" mirror configure "$root/mirror" --bookmark main --mode full | python3 -c 'import json,sys;s=json.load(sys.stdin);assert s["configured"] and not s["enabled"]'
"$BIN" mirror sync | python3 -c 'import json,sys;assert json.load(sys.stdin)["state"]=="disabled"'
test ! -e "$root/mirror"
"$BIN" mirror enable | python3 -c 'import json,sys;s=json.load(sys.stdin);assert s["enabled"] and s["configured"]'
mkdir src build bin same same-dir
printf 'int main(void){return 0;}\n' > src/main.c
printf '#!/bin/sh\nprintf "ok\\n"\n' > build/build.sh
chmod +x build/build.sh
cc -o bin/test src/main.c
printf 'A\000\377' > same/bytes.bin
printf 'different\n' > same-dir/text
ln -s same/bytes.bin alias
"$BIN" commit -m 'A'
A=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark create main -r "$A"
printf 'not published\n' > dirty.txt
heads=.jj/repo/op_heads/heads
find "$heads" -type f -printf '%f\n' | sort > "$root/heads.before"
"$BIN" mirror sync > "$root/A.json"
find "$heads" -type f -printf '%f\n' | sort > "$root/heads.after"
cmp "$root/heads.before" "$root/heads.after"
GA=$(python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="synced" and d["native_head"]==sys.argv[1];print(d["git_head"])' "$A" < "$root/A.json")
git --git-dir="$root/mirror" fsck --full --strict --no-dangling
git clone -q "$root/mirror" "$root/client"
test "$(git -C "$root/client" rev-parse HEAD)" = "$GA"
cmp same/bytes.bin "$root/client/same/bytes.bin"
cmp bin/test "$root/client/bin/test"
test -x "$root/client/bin/test"
"$root/client/bin/test"
test "$("$root/client/build/build.sh")" = ok
test "$(readlink "$root/client/alias")" = same/bytes.bin
test ! -e "$root/client/dirty.txt"
test "$(git --git-dir="$root/mirror" cat-file commit "$GA" | grep '^slicevcs-native-id ')" = "slicevcs-native-id $A"
"$BIN" mirror sync > "$root/retry.json"
python3 - "$root/retry.json" "$GA" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d["state"]=="unchanged" and d["git_head"]==sys.argv[2],d
assert d["counts"]["files_written"]==0 and d["counts"]["trees_written"]==0,d
PY
rm dirty.txt
mv same-dir/text same-dir/renamed
printf 'B\n' > same-dir/renamed
touch -m -d @1700000002 same-dir/renamed
"$BIN" commit -m 'B'
B=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark set main -r "$B"
"$BIN" mirror sync > "$root/B.json"
GB=$(python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="synced" and d["counts"]["files_written"]==1 and d["counts"]["cache_hits"]>0,d;print(d["git_head"])' < "$root/B.json")
test "$(git --git-dir="$root/mirror" rev-parse "$GB^")" = "$GA"
git --git-dir="$root/mirror" fsck --full --strict --no-dangling
git -C "$root/client" pull -q --ff-only
test ! -e "$root/client/same-dir/text"
cmp same-dir/renamed "$root/client/same-dir/renamed"
cmp bin/test "$root/client/bin/test"
# Replay an interruption after CAS but before completion of the mapping
# receipt. This is a deterministic state fixture, not a power-loss claim.
python3 - "$root/mirror/SLICEVCS_MIRROR_MAP_V1.json" "$GA" "$GB" <<'PY'
import json,sys
p,a,b=sys.argv[1:]
m=json.load(open(p)); assert m["published"]==b and m["pending"] is None
m["published"]=a;m["pending"]=b
with open(p,"w") as f: json.dump(m,f)
PY
"$BIN" mirror sync | python3 -c 'import json,sys;assert json.load(sys.stdin)["state"]=="unchanged"'
python3 - "$root/mirror/SLICEVCS_MIRROR_MAP_V1.json" "$GB" <<'PY'
import json,sys
m=json.load(open(sys.argv[1]));assert m["published"]==sys.argv[2] and m["pending"] is None
PY
# Ordered merge parents and a side branch: no conflict in this fixture.
"$BIN" new "$A"
printf 'side\n' > independent-side
"$BIN" commit -m 'C side'
C=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" new "$B" "$C"
"$BIN" commit -m 'M ordered merge'
M=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark set main -r "$M"
"$BIN" mirror sync > "$root/M.json"
GM=$(python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="synced";print(d["git_head"])' < "$root/M.json")
GC=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["commits"][sys.argv[2]])' "$root/mirror/SLICEVCS_MIRROR_MAP_V1.json" "$C")
test "$(git --git-dir="$root/mirror" show -s --format=%P "$GM")" = "$GB $GC"
git --git-dir="$root/mirror" fsck --full --strict --no-dangling
# External local divergence must not be overwritten.
git --git-dir="$root/mirror" update-ref refs/heads/main "$GA" "$GM"
if "$BIN" mirror sync; then echo 'divergence silently overwritten'; exit 1; fi
test "$(git --git-dir="$root/mirror" rev-parse main)" = "$GA"
# Nor may a mirror directory be adopted or an existing path overwritten.
mkdir "$root/occupied"; printf untouched > "$root/occupied/sentinel"
if "$BIN" mirror configure "$root/occupied" --bookmark main --mode full; then exit 1; fi
test "$(cat "$root/occupied/sentinel")" = untouched
# An independent native root cannot reuse a mirror owned by another root.
mkdir "$root/other"
(cd "$root/other"; "$BIN" init-slice "${mode[@]}"; if "$BIN" mirror configure "$root/mirror" --bookmark main --mode full; then exit 1; fi)
# Original imported parent OID, binary, executable and symlink survive a
# new native commit. A non-ancestor side-branch's unique object stays absent.
mkdir "$root/original-work"
git -C "$root/original-work" init -q --object-format=sha1 -b main
cd "$root/original-work"
printf 'original\000\377' > payload
printf '#!/bin/sh\nprintf "original\\n"\n' > script
chmod +x script
ln -s payload link
git add payload script link; git commit -qm imported
ORIGINAL=$(git rev-parse HEAD)
git update-index --add --cacheinfo 160000,1111111111111111111111111111111111111111,external
git commit -qm gitlink
ORIGINAL=$(git rev-parse HEAD)
git switch -qc other
printf 'never exported\n' > private-other
git add private-other; git commit -qm 'unselected side'
SIDE=$(git rev-parse HEAD:private-other)
git switch -q main
git clone -q --mirror . "$root/original"
cd "$root"
"$BIN" import-git "$root/original" "$root/imported" "${mode[@]}"
cd "$root/imported"
"$BIN" new main
printf 'new native\n' > native-file
"$BIN" commit -m 'native child'
NATIVE=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" bookmark set main -r "$NATIVE"
"$BIN" mirror configure "$root/imported-mirror" --bookmark main --mode full
"$BIN" mirror sync > "$root/imported.json"
GI=$(python3 -c 'import json,sys;d=json.load(sys.stdin);assert d["state"]=="synced";print(d["git_head"])' < "$root/imported.json")
test "$(git --git-dir="$root/imported-mirror" rev-parse "$GI^")" = "$ORIGINAL"
git --git-dir="$root/imported-mirror" fsck --full --strict --no-dangling
git --git-dir="$root/imported-mirror" show "$ORIGINAL:payload" | cmp - "$root/original-work/payload"
git --git-dir="$root/imported-mirror" ls-tree "$ORIGINAL" external | grep '^160000 commit 1111111111111111111111111111111111111111'
if git --git-dir="$root/imported-mirror" cat-file -e "$SIDE"; then echo 'unselected history leaked';exit 1;fi
git clone -q "$root/imported-mirror" "$root/imported-client"
cmp "$root/imported-client/native-file" native-file
cmp "$root/imported-client/payload" "$root/original-work/payload"
test -x "$root/imported-client/script"
test "$(readlink "$root/imported-client/link")" = payload
echo GIT_NATIVE_MIRROR_PASS
