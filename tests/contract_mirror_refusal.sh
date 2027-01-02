#!/usr/bin/env bash
# The local Git mirror refuses a wrong destination, a changed mirror, data that
# Git cannot hold, and unknown worker data. The Git reference, its map and the
# native repository stay as they were. Local destinations only.
# This script asserts: it prints no RESULT lines.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME='Original Author' GIT_AUTHOR_EMAIL=original@example.invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"

MAP=SLICEVCS_MIRROR_MAP_V1.json
commit_of() { "$BIN" log --ignore-working-copy -r "$1" --no-graph -T commit_id; }
git_head() { git --git-dir="$mirror" rev-parse --verify refs/heads/main; }
# edit_json FILE STATEMENT: run a Python statement on the JSON value "m".
edit_json() {
    python3 -I -c '
import json, sys
path = sys.argv[1]
m = json.load(open(path))
exec(sys.argv[2])
with open(path, "w") as file:
    json.dump(m, file)
' "$1" "$2"
}
# publish TEXT: a new commit with this file content, and main on it.
publish() {
    printf '%s\n' "$1" > f.txt
    "$BIN" commit -m "$1"
    "$BIN" bookmark set main -r '@-'
}

echo '=== the destination and forced files'
parent="$WORKROOT/parent"
mirror="$parent/mirror.git"
mkdir -p "$WORKROOT/native/sub/build" "$parent"
cd "$WORKROOT/native"
"$BIN" init-slice
printf 'out.bin\n' > .gitignore
printf 'binary\n' > sub/build/out.bin
"$BIN" file track --include-ignored sub/build/out.bin
printf 'a\n' > f.txt
# This makes the lock file, so that it is not seen as a change below.
"$BIN" mirror enable
repo="$PWD/.jj/repo"
watched=("$repo" "$parent")
refused 'the destination is in the workspace' 'mirror must be outside native workspace and control directory' \
    "$BIN" mirror configure inside.git --bookmark main
printf 'keep\n' > "$parent/file"
refused 'the destination is a file' 'mirror destination must not be a file or symlink' \
    "$BIN" mirror configure "$parent/file" --bookmark main
"$BIN" bookmark create main -r @
refused 'force-add without a destination' 'requires a configured gitignore destination' \
    "$BIN" mirror add -f --commit "$(commit_of @)" -- f.txt
accepted 'configure' "$BIN" mirror configure "$mirror" --bookmark main
generation=$(json_field generation)
accepted 'configure again' "$BIN" mirror configure "$mirror" --bookmark main
field_is 'configure again' generation "$generation"
refused 'another mode for the same destination' 'projection change requires a different new mirror destination' \
    "$BIN" mirror configure "$mirror" --bookmark main --mode full
accepted 'outbox before the first observation' "$BIN" mirror outbox
field_is 'outbox before the first observation' state unobserved
# main is still on the working-copy commit: it is not published.
refused 'sync of the working-copy commit' 'mirror requires a selected published non-working-copy commit' "$BIN" mirror sync
refused 'force-add in the working-copy commit' 'force-add requires an indexed published non-working-copy commit' \
    "$BIN" mirror add -f --commit "$(commit_of @)" -- f.txt
"$BIN" commit -m a
A=$(commit_of '@-')
equal 'main after the commit' "$(commit_of main)" "$A"
refused 'force-add below a file' 'force-add path is not a file in the committed tree' \
    "$BIN" mirror add -f --commit "$A" -- f.txt/x
accepted 'force-add an ignored file' "$BIN" mirror add -f --commit "$A" -- sub/build/out.bin
accepted 'sync' "$BIN" mirror sync
field_is 'sync' state synced
equal 'the forced file' "$(git --git-dir="$mirror" show main:sub/build/out.bin)" binary
GIT_A=$(git_head)
publish b
accepted 'sync b' "$BIN" mirror sync
GIT_B=$(git_head)

echo '=== a changed mirror'
# After each refusal the change is taken back. The next sync must work.
watched=("$repo" "$parent")
still_good() {
    accepted "after: $1" "$BIN" mirror sync
    field_is "after: $1" state unchanged
    equal "after: $1" "$(git_head)" "$GIT_B"
}
mkdir -p "$mirror/objects/info"
printf '%s\n' "$WORKROOT/other/objects" > "$mirror/objects/info/alternates"
refused 'an alternate' 'mirror cannot use alternate, graft, or shallow object storage' "$BIN" mirror sync
rm "$mirror/objects/info/alternates"
still_good 'an alternate'
mv "$mirror/refs" "$WORKROOT/refs"
printf 'x' > "$mirror/refs"
refused 'a file as the refs folder' 'invalid owned bare Git repository structure' "$BIN" mirror sync
rm "$mirror/refs"
mv "$WORKROOT/refs" "$mirror/refs"
still_good 'a file as the refs folder'
git config --file "$mirror/config" core.bare false
refused 'not bare' 'mirror must be a bare SHA-1 Git repository' "$BIN" mirror sync
git config --file "$mirror/config" core.bare true
still_good 'not bare'
mv "$mirror" "$WORKROOT/moved.git"
ln -s "$WORKROOT/moved.git" "$mirror"
refused 'a link to the mirror' 'mirror destination moved or became a symlink' "$BIN" mirror sync
rm "$mirror"
mv "$WORKROOT/moved.git" "$mirror"
still_good 'a link to the mirror'
mv "$parent" "$WORKROOT/moved"
ln -s "$WORKROOT/moved" "$parent"
refused 'a link to the parent folder' 'mirror parent moved or became a symlink' "$BIN" mirror sync
rm "$parent"
mv "$WORKROOT/moved" "$parent"
still_good 'a link to the parent folder'

mv "$mirror/$MAP" "$WORKROOT/map"
ln -s "$WORKROOT/map" "$mirror/$MAP"
refused 'a link as the map' 'invalid mirror metadata file' "$BIN" mirror sync
rm "$mirror/$MAP"
cp "$WORKROOT/map" "$mirror/$MAP"
still_good 'a link as the map'
# refused_map LABEL TEXT STATEMENT
refused_map() {
    cp "$mirror/$MAP" "$WORKROOT/map"
    edit_json "$mirror/$MAP" "$3"
    refused "$1" "$2" "$BIN" mirror sync
    cp "$WORKROOT/map" "$mirror/$MAP"
    still_good "$1"
}
refused_map 'a short native ID in the map' 'invalid native object mapping' "m['commits']['00'] = '$GIT_A'"
refused_map 'an old cache in the map' 'retired source-only cache or incompatible mirror metadata' \
    "m['skipped_files'] = {'0' * 66: 'large'}"
refused_map 'an unknown empty tree in the map' 'missing/invalid empty projected tree mapping' \
    "m['empty_trees'] = ['0' * 128 + ':' + '0' * 128]"
# A lost process can leave an intent for a reference that was never written.
edit_json "$mirror/$MAP" "m['pending'] = '$GIT_A'"
still_good 'an intent that was not executed'
equal 'the intent' "$(python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["pending"])' "$mirror/$MAP")" None

echo '=== commits that Git cannot hold'
watched=("$repo" "$mirror/refs" "$mirror/$MAP")
B=$(commit_of main)
# refused_commit LABEL TEXT VARIABLE=VALUE
refused_commit() {
    "$BIN" new "$B"
    printf '%s\n' "$1" > f.txt
    env "$3" "$BIN" commit -m "$1"
    "$BIN" bookmark set main -r '@-'
    refused "$1" "$2" "$BIN" mirror sync
    "$BIN" bookmark set main -r "$B" --allow-backwards
    still_good "$1"
}
refused_commit 'a name with an angle bracket' 'unrepresentable Git author or committer identity' 'JJ_USER=A <b'
refused_commit 'a time before 1970' 'unrepresentable Git timestamp' 'JJ_TIMESTAMP=1960-01-01T00:00:00+00:00'

echo '=== imported history with a gitlink'
link=1111111111111111111111111111111111111111
git init -q --object-format=sha1 -b main "$WORKROOT/source"
cd "$WORKROOT/source"
printf 'payload\n' > payload
git add payload
git update-index --add --cacheinfo "160000,$link,external"
git commit -qm imported
git clone -q --mirror . "$WORKROOT/source.git"
"$BIN" import-git "$WORKROOT/source.git" "$WORKROOT/imported"
cd "$WORKROOT/imported"
"$BIN" new main
imported=$(commit_of main)
publish native
mirror="$WORKROOT/imported-mirror.git"
"$BIN" mirror configure "$mirror" --bookmark main
watched=("$PWD/.jj/repo")
refused 'force-add in an imported commit' 'original Git commit paths are already tracked' \
    "$BIN" mirror add -f --commit "$imported" -- payload
accepted 'sync with a gitlink' "$BIN" mirror sync
equal 'the original parent' "$(git --git-dir="$mirror" rev-parse main^)" "$(git -C "$WORKROOT/source" rev-parse HEAD)"
equal 'the gitlink' "$(git --git-dir="$mirror" ls-tree main external)" "160000 commit $link"$'\t'external

echo '=== the local worker'
mirror="$WORKROOT/worker.git"
mkdir "$WORKROOT/worker"
cd "$WORKROOT/worker"
"$BIN" init-slice
"$BIN" bookmark create main -r @
publish a
"$BIN" mirror configure "$mirror" --bookmark main --mode full
worker=("$BIN" mirror worker --once)
accepted 'worker' "${worker[@]}"
field_is 'worker' state synced
scratch="$PWD/.jj/repo/git-mirror-worker-v1"
# blocked LABEL TEXT: one failure for good. Only --retry tries again.
blocked() {
    local before
    before=$(git_head)
    accepted "$1" "${worker[@]}"
    field_is "$1" state permanent
    if [[ $(json_field failure.message) != *"$2"* ]]; then wrong "$1: expected the failure $2"; fi
    accepted "$1, again" "${worker[@]}"
    field_is "$1, again" state permanent
    equal "$1" "$(git_head)" "$before"
}
recovered() {
    accepted "$1, retry" "${worker[@]}" --retry
    field_is "$1, retry" state synced
    equal "$1, retry" "$(git_head)" "$(json_field git_head)"
}
publish b
printf 'keep' > "$scratch/active"
blocked 'a file as the scratch folder' 'unknown worker active scratch'
equal 'the unknown scratch file' "$(cat "$scratch/active")" keep
rm "$scratch/active"
recovered 'a file as the scratch folder'
publish c
mkdir "$mirror/objects/zz"
blocked 'an unknown object folder' 'unknown Git object layout'
rmdir "$mirror/objects/zz"
recovered 'an unknown object folder'
publish d
before=$(git_head)
accepted 'another worker is active' flock "$scratch/lease" "${worker[@]}"
field_is 'another worker is active' state superseded
equal 'another worker is active' "$(git_head)" "$before"
accepted 'worker after the other worker' "${worker[@]}"
field_is 'worker after the other worker' state synced

finish_checked mirror_refusal
