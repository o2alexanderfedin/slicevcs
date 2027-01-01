#!/usr/bin/env bash
# PROTOTYPE, never merged: are conflict markers in a mounted revision practical?
# One PROTOTYPE line per criterion, and exit 0 for pass and for fail. The script
# exits non-zero only when its setup fails.
set -euo pipefail
source "$(dirname -- "${BASH_SOURCE[0]}")/lib/contract.sh"
test -c /dev/fuse

repo="$WORKROOT/repo" mnt="$WORKROOT/mount"
mkdir "$repo" "$mnt"
cd "$repo"
"$BIN" init-slice
# write_files LINE: two text files that differ in one line. large.txt is about 200 KiB.
write_files() {
    mkdir -p sub
    printf 'top\n%s\nbottom\n' "$1" > small.txt
    { seq 1 18000; printf '%s\n' "$1"; seq 18001 36000; } > sub/large.txt
}
write_files base
printf 'clean\n' > clean.txt
"$BIN" commit -m base
BASE=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" new "$BASE"
write_files left
A=$("$BIN" log -r @ --no-graph -T commit_id)
"$BIN" new "$BASE"
write_files right
B=$("$BIN" log -r @ --no-graph -T commit_id)
# The on-disk workspace writes the reference files here.
"$BIN" new "$A" "$B"
C=$("$BIN" log -r @ --no-graph -T commit_id)
[[ $("$BIN" log -r @ --no-graph -T 'if(conflict, "conflict", "clean")') == conflict ]]
grep -q '^<<<<<<<' small.txt
grep -q '^<<<<<<<' sub/large.txt
observe 'on-disk small.txt' cat small.txt
observe 'on-disk sizes' stat -c '%s %n' small.txt sub/large.txt clean.txt

"$BIN" mount-revision "$C" "$mnt" > "$WORKROOT/logs/mount.log" 2>&1 &
mpid=$!
cleanup() {
    local status=$?
    if mountpoint -q "$mnt"; then fusermount3 -u "$mnt" || true; fi
    kill "$mpid" 2>/dev/null || true
    wait "$mpid" || true
    if [[ $status != 0 ]]; then observe 'mount log' cat "$WORKROOT/logs/mount.log"; fi
    exit "$status"
}
trap cleanup EXIT
for _ in $(seq 1 100); do
    if mountpoint -q "$mnt"; then break; fi
    kill -0 "$mpid"
    sleep 0.2
done
mountpoint -q "$mnt"
observe 'mount type' findmnt -n -o FSTYPE "$mnt"
[[ $observed_out == fuse* ]]
observe 'mounted files' timeout 30 find "$mnt" -type f -printf '%P %s\n'

# check_read FILE OFFSET COUNT: stat size equals the bytes read, and a read of
# COUNT bytes at OFFSET equals the same part of the full read.
check_read() {
    local file="$mnt/$1" size got
    size=$(timeout 30 stat -c %s "$file") || return 1
    timeout 30 cat "$file" > "$WORKROOT/full" || return 1
    got=$(stat -c %s "$WORKROOT/full")
    printf '  %s: stat %s bytes, read %s bytes, part at %s\n' "$1" "$size" "$got" "$2"
    [[ $size == "$got" ]] && ((size > $2 + $3)) || return 1
    timeout 30 dd if="$file" bs=64k iflag=skip_bytes,count_bytes skip="$2" count="$3" status=none \
        > "$WORKROOT/part" || return 1
    tail -c +$(($2 + 1)) "$WORKROOT/full" | head -c "$3" > "$WORKROOT/expected_part" || true
    cmp "$WORKROOT/part" "$WORKROOT/expected_part"
}

one=pass two=pass three=pass
check_read small.txt 5 20 || one=fail
check_read sub/large.txt 150000 5000 || one=fail

for f in small.txt sub/large.txt clean.txt; do
    observe "cmp $f with the on-disk file" timeout 30 cmp "$mnt/$f" "$repo/$f"
    [[ $observed_rc == 0 ]] || two=fail
done

for pair in 'small.txt:^<<<<<<<' 'sub/large.txt:^<<<<<<<' 'clean.txt:^clean$'; do
    f=${pair%%:*}
    timeout 30 cat "$mnt/$f" > /dev/null || three=fail
    observe "grep $f" timeout 30 grep -e "${pair#*:}" "$mnt/$f"
    [[ $observed_rc == 0 ]] || three=fail
    observe "sha256sum $f" timeout 30 sha256sum "$mnt/$f"
    [[ $observed_rc == 0 ]] || three=fail
done

observe 'mount log' cat "$WORKROOT/logs/mount.log"
printf 'PROTOTYPE criterion_1 %s\n' "$one"
printf 'PROTOTYPE criterion_2 %s\n' "$two"
printf 'PROTOTYPE criterion_3 %s\n' "$three"
finish marker_prototype
