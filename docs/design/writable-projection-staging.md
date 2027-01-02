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
slicevcs diff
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
`status` and `diff` show staged edits and leave them staged (see below). Every
other command that takes a snapshot of the working copy, such as `log`, saves
them into operation history; `commit` then records the revision through the
standard existing Jujutsu workflow. `project-overlay-status` emits JSON with
the baseline and optional staged root, without snapshotting or changing
repository operations.

## Staged edits in status and diff

In a writable projection, `status` (also `st`) and `diff` show the staged edits.
They write no operation and no commit, and they do not change
`projection.json`. As any read command, they can save a joined tree of several
commits or a missing index. Read-only projections and on-disk workspaces do not change.

- All other commands save the staged edits as before.
- `@` and templates still describe the commit, not the staged edits. Thus `@`
  can show `(empty)` while `status` lists changes.
- The `status` hint means that the staged edits are not in `@` yet. The next
  command that saves the workspace, such as `slicevcs commit`, records them.
  If the staged edits undo the changes of `@`, the list is empty but the hint
  stays: the next save removes those changes from `@`.
- A `diff` form that names `@` uses the staged content for `@`: `diff`, `-r @`,
  a range that ends at `@`, and `--from` or `--to` when a side is `@`. A form
  that does not name `@`, such as `-r @-`, shows committed content.
  `--ignore-working-copy` and `--at-op` also show committed content. `diff`
  prints no hint.
- While edits are staged, `diff -r` with several heads that include `@` is
  refused. Use `-r @`, or use `--from` and `--to`.
- With several operation heads, `status` and `diff` stop and change nothing.
  Run `slicevcs log --ignore-working-copy` once. It joins the heads and keeps
  the staged edits. Then run the command again.
- In a stale workspace, `status` and `diff` fail, also with
  `snapshot.auto-update-stale=true`, because the automatic update can move
  staged edits into a second commit
  ([after an interrupted rebase](storage-and-vcs-contract.md#after-an-interrupted-rebase)).
- A `status` that runs at the same time as `project-write` shows the state
  before or after that write.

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
It also checks that `status` and each `diff` form show the staged edits and
write nothing, the refusals above, and `status` during `project-write`.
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
