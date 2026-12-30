#!/usr/bin/env bash
# Reconstruct an imported SHA-1 mirror without using the original source.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
root="$WORKROOT/git-export-${PACKED_TREES:-0}"
mkdir -p "$root/work" "$root/config"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid JJ_CONFIG_DIR="$root/config"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME='Export Test' GIT_AUTHOR_EMAIL=export@example.invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
git -C "$root/work" init -q --object-format=sha1 -b main
cd "$root/work"
printf 'root\0binary\377' > data.bin
printf '%s\n' '#!/bin/sh' 'printf "ok\n"' > program
chmod +x program
ln -s data.bin alias
git add data.bin program alias
git commit -qm initial
A=$(git rev-parse HEAD)
git update-index --add --cacheinfo 160000,1111111111111111111111111111111111111111,external
git commit -qm gitlink
git switch -qc side
printf 'side' > side.txt
git add side.txt
git commit -qm side
git switch -q main
printf 'main' > main.txt
git add main.txt
git commit -qm main
git merge -q --no-ff -m 'ordered merge' side
git tag -a -m 'annotated tag' v1
git tag -a -m 'blob tag' blob-tag HEAD:data.bin
git tag -a -m 'tree tag' tree-tag 'HEAD^{tree}'
git tag -a -m 'nested tag' nested-tag v1
git clone -q --mirror "$root/work" "$root/source"
git --git-dir="$root/source" update-ref refs/custom/blob "$(git rev-parse HEAD:data.bin)"
git --git-dir="$root/source" symbolic-ref refs/custom/symbolic refs/heads/main
if [[ "${PACKED_TREES:-0}" == 1 ]];then
    git --git-dir="$root/source" update-ref --no-deref HEAD "$A"
fi
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]];then extra+=(--packed-trees);fi
cd "$root"
"$BIN" import-git "$root/source" "$root/native" "${extra[@]}"
(cd "$root/native"; "$BIN" verify-git-import "$root/source")
# Original path no longer exists. Export reads only native content and the
# frozen import's original metadata stream, not original Git storage.
mv "$root/source" "$root/original"
test ! -e "$root/source"
if (cd "$root/native"; "$BIN" export-git "$root/no-opt-in");then echo 'implicit full-history export';exit 1;fi
test ! -e "$root/no-opt-in"
# Explicitly excluded uncommitted files must not be silently snapshotted.
printf 'unpublished data' > "$root/native/dirty.txt"
heads="$root/native/.jj/repo/op_heads/heads"
find "$heads" -maxdepth 1 -type f -printf '%f\n' | sort > "$root/heads-before"
(cd "$root/native"; "$BIN" export-git --imported-history-only "$root/export") | tee "$root/export.log"
grep -q '^EXPORT_COMPLETE:' "$root/export.log"
grep -q 'uncommitted_worktree=excluded_uninspected' "$root/export.log"
find "$heads" -maxdepth 1 -type f -printf '%f\n' | sort > "$root/heads-after"
cmp "$root/heads-before" "$root/heads-after"
test "$(cat "$root/native/dirty.txt")" = 'unpublished data'
rm "$root/native/dirty.txt"
test ! -e "$root/export/EXPORT_INCOMPLETE"
git --git-dir="$root/export" fsck --full --no-dangling
fmt='%(refname)%09%(objectname)%09%(objecttype)%09%(symref)'
for dir in original export;do
    git --git-dir="$root/$dir" for-each-ref --format="$fmt" > "$root/$dir.refs"
    git --git-dir="$root/$dir" rev-list --reverse --topo-order --all > "$root/$dir.parents"
    git --git-dir="$root/$dir" rev-parse --verify HEAD > "$root/$dir.head"
    git --git-dir="$root/$dir" symbolic-ref -q HEAD > "$root/$dir.symhead" || test "$?" -eq 1
done
for feature in refs parents head symhead;do cmp "$root/original.$feature" "$root/export.$feature";done
# Independent normal Git client can clone, checkout and use the exported
# executable, symlink and exact binary bytes.
git clone -q "$root/export" "$root/client"
git -C "$root/client" checkout -q main
cmp "$root/work/data.bin" "$root/client/data.bin"
test ! -e "$root/client/dirty.txt"
test -x "$root/client/program"
test "$("$root/client/program")" = ok
test -L "$root/client/alias"
test "$(readlink "$root/client/alias")" = data.bin
test "$(git -C "$root/client" ls-tree HEAD external)" = "$(git -C "$root/work" ls-tree HEAD external)"
(cd "$root/native"; "$BIN" verify-git-import "$root/export")
# Never overwrite an existing directory, even if empty or not a Git repo.
mkdir "$root/occupied"
printf untouched > "$root/occupied/sentinel"
if (cd "$root/native"; "$BIN" export-git --imported-history-only "$root/occupied");then echo 'overwrote destination';exit 1;fi
test "$(cat "$root/occupied/sentinel")" = untouched
test "$(find "$root/occupied" -mindepth 1 -maxdepth 1 | wc -l)" -eq 1
# Corruption of raw original metadata must never produce a complete export.
raw="$root/native/.jj/repo/store/git-import-v1/metadata.bin"
cp "$raw" "$root/raw-backup"
python3 - "$raw" <<'PY'
import sys
with open(sys.argv[1], "r+b") as f:
    a=f.read(1);assert a
    f.seek(0);f.write(bytes([a[0]^1]))
PY
if (cd "$root/native"; "$BIN" export-git --imported-history-only "$root/bad");then echo 'corrupt metadata exported';exit 1;fi
test -f "$root/bad/EXPORT_INCOMPLETE"
cp "$root/raw-backup" "$raw"
# A native-only bookmark (even at an imported commit) cannot disappear
# silently, and a native-only anonymous published head is also refused.
(cd "$root/native"; "$BIN" bookmark create native-only -r main)
if (cd "$root/native"; "$BIN" export-git --imported-history-only "$root/extra-ref");then echo 'native bookmark silently ignored';exit 1;fi
test ! -e "$root/extra-ref"
(cd "$root/native"; "$BIN" bookmark delete native-only)
# A changed mapped native ref is not a frozen mirror; fail before creating
# any destination rather than exporting an apparently up-to-date Git view.
NATIVE_MAIN=$(cd "$root/native"; "$BIN" log --ignore-working-copy -r main --no-graph -T commit_id)
(cd "$root/native"; "$BIN" bookmark delete main)
if (cd "$root/native"; "$BIN" export-git --imported-history-only "$root/changed");then echo 'changed ref exported';exit 1;fi
test ! -e "$root/changed"
(cd "$root/native"; "$BIN" bookmark create main -r "$NATIVE_MAIN"; "$BIN" new main)
if (cd "$root/native"; "$BIN" export-git --imported-history-only "$root/anonymous");then echo 'native anonymous head silently ignored';exit 1;fi
test ! -e "$root/anonymous"
echo GIT_EXPORT_ROUNDTRIP_PASS
