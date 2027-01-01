#!/usr/bin/env bash
# Native .slicevcsignore qualification; FUSE optional, no external Git server.
set -euo pipefail
: "${BIN:?exact SliceVCS binary}" "${WORKROOT:?isolated scratch}"
export JJ_USER=SliceVCS-Test JJ_EMAIL=fixture@example.invalid
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=$GIT_AUTHOR_NAME GIT_COMMITTER_EMAIL=$GIT_AUTHOR_EMAIL
root="$WORKROOT/native-ignore-${PACKED_TREES:-0}"
mkdir -p "$root/config"
export JJ_CONFIG_DIR="$root/config"
flags=()
if [[ "${PACKED_TREES:-0}" == 1 ]]; then flags+=(--packed-trees); fi

"$BIN" pool-init "$root/pool"
for mode in standalone pooled; do
    dir="$root/$mode"; mkdir "$dir"
    extra=("${flags[@]}")
    if [[ "$mode" == pooled ]]; then extra+=(--pool "$root/pool"); fi
    cd "$dir"
    "$BIN" init-slice "${extra[@]}"
    test "$(cat .jj/working_copy/type)" = slice-local-ignore-v1
    mkdir -p nested ignored-parent nested/deep symlink-rules
    printf '/git-only.bin\nnested/*.bin\n' > .gitignore
    cat > .slicevcsignore <<'IGNORE'
# native ignore controls only automatic native capture
*.tmp
!keep.tmp
ignored-parent/
!ignored-parent/keep
/root-only
**/depth.bin
name\ with\ space
\#hash
/manual.skip
/explicit.bin
IGNORE
    printf '%s\n' 'literal\ ' >> .slicevcsignore
    cat > nested/.slicevcsignore <<'IGNORE'
!nested.tmp
/local.bin
IGNORE
    printf 'source only if used as rules\n' > rules-not-ignore
    printf 'should-still-track\n' >> rules-not-ignore
    ln -s ../rules-not-ignore symlink-rules/.slicevcsignore
    python3 - <<'PY'
from pathlib import Path
for name in ("git-only.bin", "try.tmp", "keep.tmp", "ignored-parent/keep",
             "ignored-parent/drop", "root-only", "nested/root-only",
             "nested/deep/depth.bin", "name with space", "#hash", "literal ",
             "manual.skip", "tracked.dat", "nested/nested.tmp", "nested/any.tmp",
             "nested/local.bin", "nested/git-only.bin", "symlink-rules/should-still-track"):
    Path(name).write_bytes((name+"\n").encode())
# Larger than JJ's former 1 MiB built-in default; no size/type heuristics.
Path("arbitrary.bin").write_bytes(bytes(range(256))*5000)
PY
    # Independent Git oracle: same directory layout and the standard matcher,
    # but substitute native rule filenames for the oracle's .gitignore only.
    # The original .gitignore in SliceVCS is an ordinary tracked data file.
    python3 - "$dir" "$root/$mode-oracle" <<'PY'
import pathlib, shutil, subprocess, sys
src, dst = map(pathlib.Path, sys.argv[1:])
dst.mkdir()
subprocess.run(["git", "init", "-q", str(dst)],check=True)
paths=[]
for p in src.rglob("*"):
    rel=p.relative_to(src)
    if ".jj" in rel.parts or p.is_dir():
        continue
    if rel.name in (".gitignore", ".slicevcsignore"):
        continue
    q=dst/rel
    q.parent.mkdir(parents=True,exist_ok=True)
    shutil.copyfile(p,q)
    paths.append(str(rel))
for p in src.rglob(".slicevcsignore"):
    rel=p.relative_to(src)
    if ".jj" in rel.parts:
        continue
    out=(dst/rel).with_name(".gitignore")
    out.parent.mkdir(parents=True,exist_ok=True)
    if p.is_symlink():
        out.symlink_to(p.readlink())
    else:
        shutil.copyfile(p,out)
out=subprocess.run(["git","-C",str(dst),"check-ignore","--no-index","-z","--stdin"],
    input=b"\0".join(p.encode() for p in paths)+b"\0",capture_output=True)
assert out.returncode in (0,1),out.stderr
ignored=set(out.stdout.decode().split("\0"))-{""}
expected=(set(paths)-ignored)|{".gitignore",".slicevcsignore","nested/.slicevcsignore","symlink-rules/.slicevcsignore"}
assert {"git-only.bin","nested/git-only.bin","arbitrary.bin","nested/nested.tmp",
        "nested/root-only","symlink-rules/should-still-track","keep.tmp"} <= expected
assert {"try.tmp","ignored-parent/drop","ignored-parent/keep","root-only",
        "nested/deep/depth.bin","nested/local.bin","manual.skip","name with space",
        "#hash","literal "} <= ignored
(dst/"expected").write_text("\n".join(sorted(expected))+"\n")
PY
    "$BIN" commit -m initial
    A=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" file list -r "$A" | LC_ALL=C sort > "$root/$mode-actual"
    cmp "$root/$mode-oracle/expected" "$root/$mode-actual"
    "$BIN" file show -r "$A" arbitrary.bin > "$root/$mode-binary"
    cmp arbitrary.bin "$root/$mode-binary"

    # A later rule cannot remove already tracked paths. An exact explicit
    # force-track can add an ignored path, including below an ignored parent;
    # its siblings remain ignored.
    printf '/tracked.dat\n' >> .slicevcsignore
    printf 'changed tracked\n' > tracked.dat
    "$BIN" file track --include-ignored manual.skip ignored-parent/keep
    "$BIN" commit -m force
    B=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" file show -r "$B" tracked.dat | grep -Fx 'changed tracked'
    "$BIN" file show -r "$A" tracked.dat | grep -Fx 'tracked.dat'
    "$BIN" file show -r "$B" ignored-parent/keep | grep -Fx 'ignored-parent/keep'
    if "$BIN" file show -r "$B" ignored-parent/drop > /dev/null 2>&1; then exit 1; fi
    printf 'updated forced\n' > manual.skip
    "$BIN" commit -m updated
    C=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" file show -r "$C" manual.skip | grep -Fx 'updated forced'
    "$BIN" file untrack manual.skip
    test -f manual.skip
    "$BIN" commit -m untracked
    D=$("$BIN" log -r '@-' --no-graph -T commit_id)
    if "$BIN" file show -r "$D" manual.skip > /dev/null 2>&1; then exit 1; fi
    "$BIN" file show -r "$C" manual.skip | grep -Fx 'updated forced'
    rm ignored-parent/keep
    "$BIN" commit -m removed
    E=$("$BIN" log -r '@-' --no-graph -T commit_id)
    printf 'recreated ignored\n' > ignored-parent/keep
    "$BIN" commit -m recreated
    F=$("$BIN" log -r '@-' --no-graph -T commit_id)
    for rev in "$E" "$F"; do
        if "$BIN" file show -r "$rev" ignored-parent/keep > /dev/null 2>&1; then exit 1; fi
    done
    "$BIN" file show -r "$B" ignored-parent/keep | grep -Fx 'ignored-parent/keep'

    # Explicit user-specified JJ size limits still work; no built-in cap.
    cp arbitrary.bin size-limited.bin
    "$BIN" --config 'snapshot.max-new-file-size=1048576' file list > "$root/$mode-size-before" 2> "$root/$mode-size-hint"
    grep -Fq 'Add the file(s) to `.slicevcsignore`' "$root/$mode-size-hint"
    grep -Fq 'Run `slicevcs config set --repo snapshot.max-new-file-size' "$root/$mode-size-hint"
    if grep -Fxq size-limited.bin "$root/$mode-size-before"; then exit 1; fi
    "$BIN" --ignore-working-copy file list > "$root/$mode-size"
    if grep -Fxq size-limited.bin "$root/$mode-size"; then exit 1; fi
    "$BIN" file list | grep -Fx size-limited.bin
    "$BIN" commit -m unlimited-default

    if [[ "$mode" == pooled ]]; then
        mkdir "$root/pooled-other"
        (
            cd "$root/pooled-other"
            "$BIN" init-slice "${flags[@]}" --pool "$root/pool"
            printf 'arbitrary.bin\n' > .slicevcsignore
            printf 'different independent policy\n' > arbitrary.bin
            "$BIN" commit -m other-root
            Z=$("$BIN" log -r '@-' --no-graph -T commit_id)
            if "$BIN" file show -r "$Z" arbitrary.bin > /dev/null 2>&1; then exit 1; fi
        )
        "$BIN" file show -r "$A" arbitrary.bin > "$root/pooled-history"
        cmp "$root/pooled-binary" "$root/pooled-history"
        "$BIN" bookmark create explicit-stage -r "$A"
        "$BIN" overlay-init "$A" "$root/pooled-explicit" --bookmark explicit-stage
        printf 'pooled explicit binary\0\377' > "$root/pooled-input"
        "$BIN" overlay-put "$root/pooled-explicit" explicit.bin "$root/pooled-input"
        receipt=$("$BIN" overlay-publish "$root/pooled-explicit" --message explicit --request-id native-ignore-explicit)
        P=$(python3 - "$receipt" <<'PY2'
import json,sys
r=json.loads(sys.argv[1]); assert r["status"]=="published",r
print(r["head"])
PY2
)
        "$BIN" file show -r "$P" explicit.bin > "$root/pooled-explicit-actual"
        cmp "$root/pooled-input" "$root/pooled-explicit-actual"
        echo "NATIVE_IGNORE_POOLED_EXPLICIT_STAGE_PASS packed=${PACKED_TREES:-0}"
    else
        # Explicit projected staging is not automatic untracked discovery.
        # An explicitly written ignored path must not be silently discarded.
        "$BIN" project-add "$root/projected" --name projected --writable
        printf 'explicit binary\0\377' > "$root/explicit-input"
        (
            cd "$root/projected"
            "$BIN" new "$A"
            "$BIN" project-write explicit.bin "$root/explicit-input"
            "$BIN" commit -m explicit-staging
            P=$("$BIN" log -r '@-' --no-graph -T commit_id)
            "$BIN" file show -r "$P" explicit.bin > "$root/explicit-actual"
            cmp "$root/explicit-input" "$root/explicit-actual"
            # A kernel-backed writable projection is a separate explicit
            # staging path; require actual /dev/fuse when opted into this test.
            if [[ "${REQUIRE_FUSE:-0}" == 1 ]]; then
                test -c /dev/fuse
                "$BIN" new "$A"
                mkdir "$root/fuse"
                "$BIN" project-mount "$root/fuse" --writable > "$root/fuse.log" 2>&1 &
                mpid=$!
                cleanup() {
                    if mountpoint -q "$root/fuse"; then fusermount3 -u "$root/fuse" || true; fi
                    kill "$mpid" 2>/dev/null || true
                    wait "$mpid" 2>/dev/null || true
                }
                trap cleanup EXIT
                for _ in $(seq 1 100); do
                    mountpoint -q "$root/fuse" && break
                    kill -0 "$mpid" || { cat "$root/fuse.log"; exit 1; }
                    sleep .2
                done
                mountpoint -q "$root/fuse"
                cp "$root/explicit-input" "$root/fuse/explicit.bin"
                cmp "$root/explicit-input" "$root/fuse/explicit.bin"
                fusermount3 -u "$root/fuse"
                wait "$mpid"
                trap - EXIT
                "$BIN" commit -m explicit-fuse
                P=$("$BIN" log -r '@-' --no-graph -T commit_id)
                "$BIN" file show -r "$P" explicit.bin > "$root/explicit-fuse-actual"
                cmp "$root/explicit-input" "$root/explicit-fuse-actual"
                echo "NATIVE_IGNORE_WRITABLE_FUSE_PASS packed=${PACKED_TREES:-0}"
            else
                echo "NATIVE_IGNORE_WRITABLE_FUSE_NOT_RUN REQUIRE_FUSE=0"
            fi
        )
    fi
    echo "NATIVE_IGNORE_CLI_PASS packed=${PACKED_TREES:-0} mode=$mode"
done

# No native ignore rules means no implicit Git path selection.
mkdir "$root/no-native-rules"
(
    cd "$root/no-native-rules"
    "$BIN" init-slice "${flags[@]}"
    printf '/ignored-by-git.bin\n' > .gitignore
    printf 'arbitrary\0\377' > ignored-by-git.bin
    "$BIN" commit -m no-native-rules
    R=$("$BIN" log -r '@-' --no-graph -T commit_id)
    "$BIN" file show -r "$R" ignored-by-git.bin > "$root/no-native-actual"
    cmp ignored-by-git.bin "$root/no-native-actual"
)
echo "NATIVE_IGNORE_NO_RULES_PASS packed=${PACKED_TREES:-0}"

# A legacy local workspace is not silently reinterpreted. Explicit migration
# changes a versioned working-copy type only and does not publish a snapshot.
mkdir "$root/legacy"
cd "$root/legacy"
"$BIN" init-slice "${flags[@]}" --legacy-git-ignore
test "$(cat .jj/working_copy/type)" = local
printf '/old-artifact\n' > .gitignore
printf 'old artifact\n' > old-artifact
printf 'original tracked\n' > tracked.dat
"$BIN" commit -m old-policy
L=$("$BIN" log -r '@-' --no-graph -T commit_id)
if "$BIN" file show -r "$L" old-artifact >/dev/null 2>&1; then exit 1; fi
printf '/new-artifact\n/tracked.dat\n' > .slicevcsignore
printf 'new artifact\n' > new-artifact
printf 'new value\n' > tracked.dat
find .jj/repo/op_heads -type f | sort > "$root/heads-before"
cp .jj/working_copy/checkout "$root/checkout-before"
"$BIN" native-ignore-enable
"$BIN" native-ignore-enable
find .jj/repo/op_heads -type f | sort > "$root/heads-after"
cmp "$root/heads-before" "$root/heads-after"
cmp "$root/checkout-before" .jj/working_copy/checkout
test "$(cat .jj/working_copy/type)" = slice-local-ignore-v1
"$BIN" commit -m new-policy
N=$("$BIN" log -r '@-' --no-graph -T commit_id)
"$BIN" file show -r "$L" tracked.dat | grep -Fx 'original tracked'
"$BIN" file show -r "$N" tracked.dat | grep -Fx 'new value'
"$BIN" file show -r "$N" old-artifact | grep -Fx 'old artifact'
if "$BIN" file show -r "$N" new-artifact >/dev/null 2>&1; then exit 1; fi
echo "NATIVE_IGNORE_EXPLICIT_MIGRATION_PASS packed=${PACKED_TREES:-0}"

# Exact imported history remains authoritative; imported .gitignore rules
# are preserved as files, not re-applied to already tracked Git history.
cd "$root"
git init -q --object-format=sha1 -b main git-source
printf 'binary.bin\n' > git-source/.gitignore
printf 'binary\0\377' > git-source/binary.bin
git -C git-source add .gitignore
git -C git-source add -f binary.bin
git -C git-source commit -qm imported
git clone -q --mirror git-source mirror.git
"$BIN" import-git "${flags[@]}" mirror.git imported
cd imported
test "$(cat .jj/working_copy/type)" = slice-local-ignore-v1
"$BIN" verify-git-import ../mirror.git
"$BIN" file show -r main binary.bin > "$root/imported-binary"
cmp "$root/git-source/binary.bin" "$root/imported-binary"
echo "NATIVE_IGNORE_IMPORT_PASS packed=${PACKED_TREES:-0}"
