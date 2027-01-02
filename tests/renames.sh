#!/usr/bin/env bash
# Exact renames and merges through the real command, for plain and packed stores.
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=slicevcs-test@example.invalid
export JJ_CONFIG_DIR="$WORKROOT/config"
mkdir -p "$JJ_CONFIG_DIR" "$WORKROOT"
extra=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then extra+=(--packed-trees); fi
root="$WORKROOT/renames-${PACKED_TREES:-0}"
mkdir "$root"
# changes ARGUMENTS...: the change lines of the command, sorted.
changes() {
    printf -- '--- %s\n' "$*" >&2
    "$BIN" "$@" > "$root/out.txt"
    cat "$root/out.txt" >&2
    sed -n '/^[A-Z] /p' "$root/out.txt" | LC_ALL=C sort
}
# shows EXPECTED ARGUMENTS...: the change lines are the lines of EXPECTED.
shows() {
    local expected=$1
    shift
    changes "$@" | diff <(LC_ALL=C sort "$expected") -
}

mkdir "$root/repo"
cd "$root/repo"
"$BIN" init-slice "${extra[@]}"
mkdir p
printf 'moved\n' > old.txt
printf 'mode\n' > tool.sh
ln -s old-target link
: > empty
printf 'shared\n' > p/name
"$BIN" commit -m base
mv old.txt new.txt
mv tool.sh run.sh
chmod +x run.sh
mv link link-moved
mv empty empty-moved
mkdir a z
cp p/name a/other
cp p/name z/name
rm p/name
rmdir p
# Same content under two new names: the first path in byte order is the rename.
printf '%s\n' 'R {old.txt => new.txt}' 'R {tool.sh => run.sh}' 'R {link => link-moved}' \
    'D empty' 'A empty-moved' 'R {p/name => a/other}' 'A z/name' > "$root/renames.expected"
shows "$root/renames.expected" status
shows "$root/renames.expected" diff --summary
"$BIN" diff --git > "$root/git.txt"
cat "$root/git.txt"
for line in 'rename from old.txt' 'rename to new.txt' 'rename from p/name' 'rename to a/other' \
    'rename from link' 'rename to link-moved' 'rename from tool.sh' 'rename to run.sh' \
    'old mode 100644' 'new mode 100755'; do
    grep -qxF -- "$line" "$root/git.txt"
done
"$BIN" commit -m renames
shows "$root/renames.expected" log --summary --no-graph -r @-
shows "$root/renames.expected" show --summary @-
echo "RENAMES_PASS packed=${PACKED_TREES:-0}"
