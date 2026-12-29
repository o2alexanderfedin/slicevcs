#!/usr/bin/env bash
set -euo pipefail
: "${BIN:?}" "${WORKROOT:?}"
cd "$WORKROOT/workspace"
store=.jj/repo/store
cp "$store/slicevcs-format" "$WORKROOT/format.expected"
mv "$store/slicevcs-format" "$WORKROOT/format.original"
if "$BIN" log --ignore-working-copy >"$WORKROOT/logs/format-missing.log" 2>&1; then
    echo "missing marker accepted"; exit 1
fi
grep -q "missing SliceVCS format marker" "$WORKROOT/logs/format-missing.log"
test ! -e "$store/slicevcs-format"
printf 'future-format\n' > "$store/slicevcs-format"
if "$BIN" log --ignore-working-copy >"$WORKROOT/logs/format-unknown.log" 2>&1; then
    echo "unknown marker accepted"; exit 1
fi
grep -q "unsupported SliceVCS store format" "$WORKROOT/logs/format-unknown.log"
test "$(cat "$store/slicevcs-format")" = future-format
mv "$WORKROOT/format.original" "$store/slicevcs-format"
cmp "$WORKROOT/format.expected" "$store/slicevcs-format"
"$BIN" log --ignore-working-copy
echo "FORMAT_PASS: missing/unknown store marker refused; valid repository reopens."
