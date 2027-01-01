# Native working-copy ignore policy (#87)

## Decision

SliceVCS is filesystem-first: by default native automatic local-disk capture
can retain source, binaries, generated data and build outputs. Git-oriented
ignore patterns often exclude artifacts that belong in native history. Use a
separate optional root or nested `.slicevcsignore` for native automatic
tracking, while preserving `.gitignore` files as ordinary native data for
Git workflows. Ignore rules are path selection, **not** a content scanner,
data retention policy, authorization boundary or secure-erasure guarantee.

The pinned JJ 0.48.0 local snapshot implementation hardcodes `.gitignore` in
directory traversal and filesystem-monitor invalidation. Its public base
ignore API only adds rules; it cannot turn off per-directory Git ignores.
A narrow checked-in dependency patch selects a different per-directory name
for a new versioned native working-copy type, reusing JJ's existing
Git-compatible matcher, tracked state, sparse fallback, force-tracking and
walker. It does not duplicate the matcher or rewrite on-disk user files.
Only native local workspaces use this new factory; legacy JJ local workspaces
retain the old factory. The [build guide](../build.md) pins both the upstream
base and the exact deterministic derived commit/tree and refuses to mutate
existing dependency checkouts.

## Native local-disk usage

For a new workspace using v0.3.2 or later:

```sh
slicevcs init-slice
printf 'temporary/\n*.scratch\n!important.scratch\n' > .slicevcsignore
printf 'bin/\n' > .gitignore           # normal Git metadata, not native exclusion
slicevcs commit -m 'capture the workspace'
# Force tracking one path that matches .slicevcsignore:
slicevcs file track --include-ignored temporary/reproduction.bin
slicevcs commit -m 'preserve the reproduction'
# To stop tracking an already ignored path, without deleting the file:
slicevcs file untrack temporary/reproduction.bin
slicevcs commit -m 'stop tracking future copies'
```

The native matcher follows Git-style syntax: nested per-directory rules,
ordered patterns/negations, anchoring, directory-only patterns, globstar,
comments/escapes, and ignored-parent traversal. An ignored parent cannot be
re-included merely by negating a child's name; explicitly force-track the
desired path or unignore its parent. Ignore files are data themselves;
symlinked rule files are not followed. Previously tracked paths are still
captured even if now ignored; deletion can make a path untracked again, and
historic versions are never retroactively removed. Invalid native paths and
unsupported special filesystem types retain existing backend restrictions.
The built-in JJ CLI 1 MiB automatic-add limit is disabled in native mode,
but explicit user size configuration is honored; the refusal hint points to the native ignore file and SliceVCS CLI. `snapshot.auto-track`
remains an explicit JJ user option. Neither global Git ignore files nor
`.gitignore` in the working copy govern this native policy.

## Compatibility and deliberate migration

Older local workspaces are identified by `.jj/working_copy/type=local`.
They continue using legacy JJ `.gitignore` behavior without silent changes.
For a deliberate migration, stop all commands/mounts using that local
working copy (including older clients). Inspect existing root and nested
`.gitignore` rules; copy only the rules you actually want natively into
corresponding `.slicevcsignore` files, and then run:

```sh
slicevcs native-ignore-enable
slicevcs status
```

The first command takes the upstream working-copy lock, clears the old
filesystem-monitor clock, and atomically records `slice-local-ignore-v1`.
It does not run a working-copy snapshot, add/remove any tracked paths,
rewrite revisions, change operation IDs or move contents. A concurrent
new-version command that opened the old type before migration revalidates
the type under the same lock and stops rather than snapshotting with stale
rules. Do not use old binaries concurrently; the new type is unsupported by
older readers. Subsequent ordinary snapshots apply native policy; previously
untracked files excluded only by Git may now become tracked. Review status
before publishing. The migration does not automatically copy, rename or
remove ignore files. It applies per ordinary local workspace independently.
`init-slice --legacy-git-ignore` is an explicit compatibility mode for new
workspaces. There is no automatic downgrade.

Git import retains already recorded history and bytes (including binaries
that were Git force-added). Its new local workspace uses native policy for
subsequent automatic tracking. Native historical commits, fixed immutable
mounts and the SliceFS store format are unchanged.

## Explicit staged/FUSE capture

A projected control workspace does not scan an ordinary filesystem tree:
`project-write`, bounded writable FUSE callbacks and pooled
`overlay-put` produce explicit immutable staged edits. Their publication
must not silently discard an edit because its path happens to match an
ignore file. Therefore `.slicevcsignore` is not a filter on those explicitly
staged trees; it does not hide a file from an immutable revision or cause
data to disappear after staging. Use local-disk native automatic capture
when ignored untracked files should stay outside a snapshot. General
untracked scratch files inside a mounted writable workspace are not yet
supported separately from its staged tree. That needs its own working-copy
state and lifecycle contract, not a filter during commit. This feature does
not broaden the existing FUSE/pooled editing, concurrency or recovery
guarantees.

## Qualification

`tests/native_ignore.sh` compares actual native CLI snapshot paths against
an independent Git ignore oracle using the same synthetic path/rule layout.
It also tests arbitrary binary size/default and explicit size settings,
tracked-rule changes, explicit force-add inside ignored parents, untrack,
deletion/recreation, historical byte preservation, independent pooled
roots, explicit CLI and pooled stage publication, legacy migration, and Git
import preservation in both native tree formats. Set `REQUIRE_FUSE=1` on a
genuine FUSE-capable environment to exercise ignored paths through actual
writable callbacks and commit. The native qualification workflow
uses the same disposable Ubuntu hosted FUSE setup as the v0.3.1 release
qualification: it builds one exact optimized binary, checks its source and
dependency provenance and hash in each fixture job, and explicitly requires
`NATIVE_IGNORE_WRITABLE_FUSE_PASS` in both layouts. A missing device, failed
mount, absent marker or `NOT_RUN` is a gate failure, never a pass. It also
repeats the prior mounted product, pooled, mirror, transport and supervisor
fixtures. The private nested Docker tmpfs default-vs-exec A/B is not a hosted
claim; the hosted gate proves its actual selected executable scratch mount
and procfs behavior. The merged #90 development qualification passed actual writable FUSE
in both layouts and optimized mirror gates ([run 53177219527](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53177219527)).
The final #104 packaging hotfix was subsequently backmerged. The
v0.3.2 release workflow now requires the same native mounted and mirror
fixtures on the exact packaged executable, plus the previous release gates. `tests/bootstrap.sh` verifies isolated
deterministic patched-source preparation, identity-independent commit
derivation and fail-closed pin/tree checks. The final-owner pool lease fix for [#91](https://github.com/o2alexanderfedin/slicevcs/issues/91) restores the parallel full Rust test harness. The mirror workflow additionally repeats all tests 30 times at eight threads and 10 times serially; no test is skipped and the independent process/concurrency fixtures remain active. The integrated candidate must pass both hosted workflows, including this actual kernel-mounted gate. No public/release or production qualification is implied by a workflow definition alone.
