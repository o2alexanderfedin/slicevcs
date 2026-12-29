#!/usr/bin/env bash
set -euo pipefail
: "${WORKROOT:?}" "${BIN:?}" "${TESTS:?}"
test ! -e /Users
test ! -S /var/run/docker.sock
python3 -c 'import os; fd=os.open("/dev/fuse",os.O_RDWR); os.close(fd)'
mkdir -p "$WORKROOT/logs"
case "$(uname -r)" in *orbstack*) sleep 45;; esac
bash "$TESTS/smoke.sh" 2>&1 | tee "$WORKROOT/logs/history.log"
bash "$TESTS/format_guard.sh" 2>&1 | tee "$WORKROOT/logs/format.log"
grep -q '^FORMAT_PASS:' "$WORKROOT/logs/format.log"
bash "$TESTS/projection_smoke.sh" 2>&1 | tee "$WORKROOT/logs/projection.log"
grep -q '^PASS: projected WorkingCopy' "$WORKROOT/logs/projection.log"
grep -q '^FUSE_PASS:' "$WORKROOT/logs/projection.log"
