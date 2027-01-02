#!/usr/bin/env bash
# Run only in disposable GitHub-hosted standard Linux VMs.
# The optimized binary and exact source checkout were verified in the workflow.
# This script does not touch Docker, host settings, credentials or remote refs.
set -euo pipefail
: "${BIN:?optimized exact binary}" "${TESTS:?exact checked-out tests}" "${WORKROOT:?unique fixture directory}"
test "${RUNNER_ENVIRONMENT:-}" = github-hosted
test "${RUNNER_OS:-}" = Linux
test "$(uname -m)" = x86_64
test -x "$BIN"
test ! -S /var/run/docker.sock; test ! -S /run/docker.sock
test ! -e /Users
base=$(realpath "$WORKROOT")
test -d "$base"; test ! -e "$base/logs"
mkdir "$base/logs"
failed=()

# Require actual kernel device and procfs behavior. This is not a simulation
# or a claim that the private nested Docker tmpfs A/B ran on this hosted VM.
preflight() {
    test -c /dev/fuse
    python3 -c 'import os; fd=os.open("/dev/fuse",os.O_RDWR); os.close(fd)'
    python3 -c 'import ctypes,os,pathlib,subprocess; c=ctypes.CDLL(None,use_errno=True); assert c.prctl(36,1,0,0,0)==0; p=pathlib.Path(f"/proc/self/task/{os.getpid()}/children"); assert p.is_file(); child=subprocess.Popen(["cat"],stdin=subprocess.PIPE,stdout=subprocess.DEVNULL); assert str(child.pid) in p.read_text().split(); child.communicate(input=b""); assert child.returncode==0'
    findmnt -T "$base" -o TARGET,SOURCE,FSTYPE,OPTIONS
    findmnt -T /dev/shm -o TARGET,SOURCE,FSTYPE,OPTIONS
    # The mirror pin expects a supported local filesystem, not an unknown
    # overlay. /dev/shm is separately used by the cross-device regression.
    case "$(stat -f -c %t "$base")" in
        ef53|58465342|9123683e|2fc12fc1|f2f52010|1021994) ;;
        *) echo "Unsupported fixture filesystem"; return 1 ;;
    esac
    test "$(stat -c %d "$base")" != "$(stat -c %d /dev/shm)"
    printf '%s\n' 'int main(void){return 0;}' > "$base/.exec-preflight.c"
    cc -o "$base/.exec-preflight" "$base/.exec-preflight.c"
    test -x "$base/.exec-preflight"
    "$base/.exec-preflight"
    rm -f -- "$base/.exec-preflight.c" "$base/.exec-preflight"
    echo HOSTED_FUSE_PROCFS_EXEC_PREFLIGHT_PASS
}
preflight 2>&1 | tee "$base/logs/preflight.log"
grep -qx HOSTED_FUSE_PROCFS_EXEC_PREFLIGHT_PASS "$base/logs/preflight.log"

# Effects: each fixture gets a new scratch directory and a bounded process
# lifetime. A successful exit alone is insufficient; require actual markers.
check() { # name regex command...
    local name=$1 marker=$2 rc=0; shift 2
    local log="$base/logs/$name.log"
    export WORKROOT="$base/$name"
    mkdir "$WORKROOT"
    echo "::group::$name"
    timeout -k 10 600 "$@" 2>&1 | tee "$log" || rc=$?
    echo "::endgroup::"
    if [[ $rc == 0 ]] && grep -Eq "$marker" "$log"; then
        echo "ok      $name"
    else
        echo "FAILED  $name (exit $rc or missing $marker)"
        failed+=("$name")
    fi
}
need_marker() { # name regex
    local name=$1 marker=$2
    if ! grep -Eq "$marker" "$base/logs/$name.log"; then
        echo "FAILED  $name (missing $marker)"
        failed+=("$name-marker")
    fi
}
need_count() { # name regex expected count
    local name=$1 marker=$2 expected=$3 n
    n=$(grep -Ec "$marker" "$base/logs/$name.log" || true)
    if [[ "$n" != "$expected" ]]; then
        echo "FAILED  $name (marker $marker count $n; required $expected)"
        failed+=("$name-count")
    fi
}
reject_marker() { # name regex
    local name=$1 marker=$2
    if grep -Eq "$marker" "$base/logs/$name.log"; then
        echo "FAILED  $name (forbidden marker $marker)"
        failed+=("$name-forbidden-marker")
    fi
}

mounted() {
    check foundation '^FUSE_PASS:' bash scripts/release/verify-mounted.sh
    need_marker foundation '^FORMAT_PASS:'
    need_marker foundation '^PASS: projected WorkingCopy'
    fixed() { mkdir "$WORKROOT/logs"; bash "$TESTS/smoke.sh"; bash "$TESTS/fixed_revision_mount.sh"; }
    export -f fixed
    check fixed-revision '^FIXED_REVISION_FUSE_PASS:' bash -e -c fixed
    check multi-root '^MULTIROOT_POOL_PASS$' bash "$TESTS/multi_root_pool.sh"
    check tranche3 '^PRODUCT_TRANCHE3_FUSE_PASS$' bash "$TESTS/product_tranche3.sh"
    need_marker tranche3 '^POOLED_IMMUTABLE_FUSE_PASS'
    need_marker tranche3 '^POOLED_OVERLAY_STAGE_PASS'
    need_marker tranche3 '^PRODUCT_TRANCHE2_FUSE_PASS$'
    need_count tranche3 '^WRITABLE_FUSE_CALLBACKS_PASS$' 2
    need_count tranche3 '^WRITABLE_FUSE_ATOMIC_RENAME_PASS$' 2
    need_count tranche3 '^POOLED_OVERLAY_PUBLICATION_PASS member=' 2
    check integration '^PRODUCT_INTEGRATION_PASS:' bash "$TESTS/product_integration.sh"
    check refs '^REF_PUBLICATION_PASS:' bash "$TESTS/ref_publication.sh"
    check retention '^RETENTION_INVENTORY_PASS ' bash "$TESTS/retention_inventory.sh"
    check metadata '^METADATA_DIFF_PASS ' bash "$TESTS/metadata_diff.sh"
    need_marker metadata '^DIFF_FORMAT_PASS '
    need_marker metadata '^GIT_ORACLE_PASS$'
    check diff-reads '^DIFF_READS_PASS wide=[0-9]+ deep=[0-9]+$' bash "$TESTS/diff_reads.sh"
    local packed
    for packed in 0 1; do
        check "import-$packed" '^GIT_FIXTURE_FUSE_PASS:' env PACKED_TREES="$packed" bash "$TESTS/git_import_fixture.sh"
        need_marker "import-$packed" '^GIT_FIXTURE_PASS:'
        if [[ "$packed" == 0 ]]; then
            need_marker "import-$packed" '^VERIFY_PASS:.*gitlink_entries=[1-9][0-9]* '
        fi
        check "writable-$packed" '^WRITABLE_OVERLAY_READONLY_FUSE_PASS$' env PACKED_TREES="$packed" REQUIRE_FUSE=1 bash "$TESTS/writable_projection.sh"
        need_marker "writable-$packed" '^WRITABLE_OVERLAY_CLI_PASS$'
        need_marker "writable-$packed" "^STAGED_STATUS_PASS packed=$packed$"
        need_marker "writable-$packed" "^STAGED_DIFF_PASS packed=$packed$"
        need_marker "writable-$packed" "^STAGED_REFUSAL_PASS packed=$packed$"
        need_marker "writable-$packed" "^STAGED_RENAME_PASS packed=$packed$"
        need_marker "writable-$packed" "^STAGED_MERGE_RENAME_PASS packed=$packed$"
        check "renames-$packed" "^RENAMES_PASS packed=$packed$" env PACKED_TREES="$packed" bash "$TESTS/renames.sh"
        need_marker "renames-$packed" "^MERGE_RENAMES_PASS packed=$packed$"
        check "path-history-$packed" "^PATH_HISTORY_PASS packed=$packed$" env PACKED_TREES="$packed" bash "$TESTS/path_history.sh"
        check "native-ignore-$packed" "^NATIVE_IGNORE_WRITABLE_FUSE_PASS packed=$packed$" env PACKED_TREES="$packed" REQUIRE_FUSE=1 bash "$TESTS/native_ignore.sh"
        need_marker "native-ignore-$packed" "^NATIVE_IGNORE_CLI_PASS packed=$packed mode=standalone$"
        need_marker "native-ignore-$packed" "^NATIVE_IGNORE_CLI_PASS packed=$packed mode=pooled$"
        need_marker "native-ignore-$packed" "^NATIVE_IGNORE_POOLED_EXPLICIT_STAGE_PASS packed=$packed$"
        need_marker "native-ignore-$packed" "^NATIVE_IGNORE_NO_RULES_PASS packed=$packed$"
        need_marker "native-ignore-$packed" "^NATIVE_IGNORE_EXPLICIT_MIGRATION_PASS packed=$packed$"
        need_marker "native-ignore-$packed" "^NATIVE_IGNORE_IMPORT_PASS packed=$packed$"
        reject_marker "native-ignore-$packed" '^NATIVE_IGNORE_WRITABLE_FUSE_NOT_RUN '
    done
    # Root only for this fixture's private network namespace, as in #104.
    check replay '^WHOLE_WORKSPACE_REPLAY_PASS' sudo --preserve-env=BIN,WORKROOT,LLVM_PROFILE_FILE bash "$TESTS/whole_workspace_replay.sh"
}
mirror() {
    : "${PACKED_TREES:?0 or 1}"
    [[ "$PACKED_TREES" == 0 || "$PACKED_TREES" == 1 ]]
    check git-export '^GIT_EXPORT_ROUNDTRIP_PASS$' bash "$TESTS/git_export_roundtrip.sh"
    check git-native '^GIT_NATIVE_MIRROR_PASS$' bash "$TESTS/git_native_mirror.sh"
    check observer '^GIT_MIRROR_OBSERVER_PASS$' bash "$TESTS/git_mirror_observer.sh"
    check pin '^GIT_MIRROR_PIN_PASS pooled=0$' bash "$TESTS/git_mirror_pin.sh"
    check worker '^GIT_MIRROR_WORKER_PASS pooled=0$' bash "$TESTS/git_mirror_worker.sh"
    check source '^GIT_MIRROR_GITIGNORE_ORACLE_PASS pooled=0$' bash "$TESTS/git_mirror_source.sh"
    check remote '^GIT_MIRROR_REMOTE_TRANSPORT_PASS pooled=0$' bash "$TESTS/git_mirror_remote.sh"
    local pooled
    for pooled in 0 1; do
        need_marker pin "^GIT_MIRROR_PIN_PASS pooled=$pooled$"
        need_marker worker "^GIT_MIRROR_WORKER_PASS pooled=$pooled$"
        need_marker source "^GIT_MIRROR_GITIGNORE_ORACLE_PASS pooled=$pooled$"
        need_marker remote "^GIT_MIRROR_REMOTE_TRANSPORT_PASS pooled=$pooled$"
        need_marker remote "^GIT_MIRROR_CI_EXACT_SHA_PASS pooled=$pooled$"
    done
    need_marker worker '^GIT_MIRROR_WORKER_CROSS_DEVICE_PASS$'
    need_marker worker '^GIT_MIRROR_WORKER_IMPORTED_PASS$'
    need_marker source '^GIT_MIRROR_GITIGNORE_IMPORTED_PASS$'
    # Actual synthetic HTTPS/SSH and supervisor tests once, as in #104.
    # #87's existing debug mirror gate also runs these and all #91 stress tests.
    if [[ "$PACKED_TREES" == 0 ]]; then
        check network '^GIT_MIRROR_HTTPS_LOOPBACK_PASS$' bash "$TESTS/git_mirror_network.sh"
        need_marker network '^GIT_MIRROR_SSH_LOOPBACK_PASS$'
        check supervisor '^GIT_MIRROR_SUPERVISOR_PASS$' env SUPERVISOR="$PWD/scripts/mirror-supervise.py" bash "$TESTS/git_mirror_supervisor.sh"
    fi
}

case "${1:-}" in
    mounted) mounted ;;
    mirror) mirror ;;
    *) echo "Usage: $0 mounted|mirror" >&2; exit 2 ;;
esac
# No successful gate if a fixture left a mount alive. The hosted VM itself
# is disposable; don't force unmount anything that isn't owned by a fixture.
if findmnt -rn -o TARGET | grep -F "$base/"; then
    failed+=(mount-leak)
fi
{
    for f in /sys/fs/cgroup/memory.max /sys/fs/cgroup/memory.peak /sys/fs/cgroup/memory.events /sys/fs/cgroup/io.stat; do
        if test -r "$f"; then printf '%s\n' "$f"; cat "$f"; fi
    done
    df -h "$base"; df -i "$base"
} 2>&1 | tee "$base/logs/resources.log"
printf 'Failed: %s\n' "${failed[*]:-none}"
[[ ${#failed[@]} == 0 ]]
if [[ "$1" == mounted ]]; then
    echo NATIVE_IGNORE_HOSTED_MOUNTED_BOTH_MODES_PASS
else
    echo NATIVE_IGNORE_HOSTED_OPTIMIZED_MIRROR_PASS
fi
