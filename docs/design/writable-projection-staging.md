# Opt-in writable projected workspace: local staging foundation

Issue #12, first implementation slice. This is a **whole-file command/API staging
prototype**, not a writable FUSE mount or a distributed transaction service.
Existing read-only projected workspaces and immutable revision mounts are unchanged.

## Workflow

From an existing native SliceVCS repository:

```sh
slicevcs project-add ../projection --name writer --writable
cd ../projection
slicevcs project-write src/new.txt /path/to/input.txt
slicevcs project-write src/new.txt /path/to/changed.txt --replace
slicevcs project-write bin/tool /path/to/tool --executable
slicevcs project-overlay-status
slicevcs project-read src/new.txt
slicevcs project-remove src/new.txt
slicevcs status
slicevcs commit -m 'Capture projected edits'
```

The control directory continues to contain only `.jj` (no checkout).
The source input is a local regular file and should remain stable during staging.
Existing files require the explicit `--replace` flag. Existing executable state
is preserved on replacement; `--executable` can enable it. The initial API
supports create/replace/remove of regular files, including new parent directories.
It refuses to replace directories, symlinks or Gitlinks, rejects non-directory
ancestors and reserved root/metadata components, and never recursively removes
a directory. Empty parents can disappear when their last tracked file is
removed, as in ordinary tree-based VCS representations.

`project-read` and the existing read-only `project-mount` consult the staged
root whenever one is present. They still do not grant writes via FUSE.
A normal Jujutsu command that snapshots the working copy (e.g. status) may
record local changes into operation history; commit then records the revision
through the standard existing Jujutsu workflow. `project-overlay-status`
instead emits JSON containing the baseline and optional staged root, without
snapshotting or changing repository operations.

## State and ordering

The read-only working-copy type and JSON version 1 are unchanged. Opt-in
`slice-projected-writable-v1` uses working-copy state version 2 with an
optional overlay root. The previous program cannot silently load a writable
projection. Neither native repository storage format (v1 or v4) is changed.

Each staging call acquires the same persistent interprocess working-copy lock
used by Jujutsu mutation and reloads both baseline and existing overlay after
the lock is held. It writes a file to the existing chunk store, using the
backend's manifest/content flush. The Jujutsu merged-tree builder rewrites
the changed path and ancestor trees. For legacy per-tree storage, the rewritten
ancestor objects and tree directory are synced; v4's packed tree appends
already flush data before index publication. Then one atomic, fsynced state
replacement selects the staged root without publishing a Jujutsu operation.
A failed edit before that state replacement leaves the previous root selected.
Unreachable newly written content is intentionally retained; GC remains
disabled.

The working-copy's old tree remains the baseline. Snapshot consumes the staged
root only in the locked in-memory state, returning it as the new tree to
Jujutsu. The on-disk state remains unchanged until normal `finish()` publishes
the updated projection state against the operation ID. Failed snapshots and
unintegrated operations therefore keep the staged root. Selecting a different
revision with outstanding staged edits or resetting over them is refused
rather than silently dropping them. Existing read-only open handles continue
using their pinned immutable root. A crash after Jujutsu operation publication
but before projection state publication is an unresolved recovery case; the
staged root is preserved and stale/divergent operation handling fails closed
instead of treating another root as equivalent.

## Qualification required

`tests/writable_projection.sh` checks each storage format using a separate
fresh work root: legacy (`PACKED_TREES=0`) and packed (`PACKED_TREES=1`).
It stages concurrent independent edits, verifies reopened exact bytes and
operation-head stability, tests invalid operations for no state change,
requires explicit replacement, verifies historical reads after snapshot and
commit, and ensures the control directory remains unmaterialized.
Set `REQUIRE_FUSE=1` on the isolated Linux runner to additionally require
the real read-only mount seeing staged root transitions while a previously
open descriptor pins its old root, and reject writes through that mount.
Unit tests cover version validation and protected path rejection.

Not yet qualified: actual FUSE write callbacks, random in-place and sparse
writes, truncate/rename/mkdir/rmdir, hardlink and symlink mutation, POSIX mode
changes, fsync semantics via mounted handles, crash/power-loss fault injection,
cross-host publication, coordinated GC, permissions and arbitrary merge
conflict resolution. This is an incremental local staging interface, not
completion of #12.
