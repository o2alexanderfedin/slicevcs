# Contract results on Linux

These are observed results on hosted Ubuntu 24.04 with synthetic data. They
describe what SliceVCS does now, not what it should do.
`tests/contract_expected.txt` keeps the stable part, and the
`Contract on Linux` workflow fails when a result changes.

## Findings for the user

1. After an interrupted rebase in a writable projection, `workspace
   update-stale` takes a staged edit out of the workspace. `@` does not have
   the file, `project-read` fails and `project-overlay-status` shows no staged
   edit. The edit is not destroyed: it is in a second, divergent commit.
   `file show` read it there and `restore --from` brought it back. The output of
   `update-stale` says `(divergent)` but does not name the file. See
   "Interrupted rebase".
2. Present behavior that the decisions for Phase 3 change:
   - Two edits of one binary file are joined without a conflict when they change
     separate lines (MERG-01).
   - Rename/delete and rename/rename give no conflict (MERG-02, MERG-03).
   - A projected workspace publishes an operation with a conflicted `@` and then
     refuses to open it (MERG-06, MERG-07).

## Conflict in a projected workspace

Commit: b01752aa3c9edc0bb88269ea303606778fb7a646
Run: https://github.com/o2alexanderfedin/slicevcs/actions/runs/53165160311

Script: `tests/contract_conflict_projection.sh`. Plain and packed trees (formats
1 and 4) gave the same values.

Setup: commits A (`left`) and B (`right`) change the same line of `f.txt`, which
is `base` below them. A writable projected workspace `writer` has a real FUSE
mount. There are two triggers:

- Merge: `new A B` in the projection, whose `@` is a new commit above the base.
- Rebase: `rebase -r writer@ -d A` from the main workspace, while the `@` of the
  projection is B.

| Step | Observed, merge | Observed, rebase |
| --- | --- | --- |
| Before: `project-read f.txt`, mounted `f.txt` | `base` | `right` |
| The trigger command | Exit 255, `unresolved root: projection supports resolved trees only` | Exit 0, `New conflicts appeared in 1 commits` |
| `@` of `writer` after it | Conflict | Conflict |
| `projection.json` after it | Version 2, the operation from before the trigger | The same |
| `status` in the projection | Exit 1, the working copy is stale | The same |
| `project-read f.txt`, mounted `f.txt` | Exit 0, `base` | Exit 0, `right` |

Each way out was tried on a new setup. "Works" means that `status` and
`project-read` then exit 0 and `@` has no conflict.

| Step | Observed, merge | Observed, rebase |
| --- | --- | --- |
| `workspace update-stale` | Exit 255, `unresolved root`. Still stale. | The same |
| `undo` | Exit 1, stale. Still stale. | The same |
| `undo --ignore-working-copy` | Exit 0. Works, shows `base`. | Exit 1: the operation was made in another workspace. Still stale. |
| `op restore <operation before> --ignore-working-copy` | Exit 0. Works, shows `base`. | Exit 0. Works, shows `right`. |
| `new A --ignore-working-copy`, then `update-stale` | Both exit 0. Works, shows `left`. | The same |
| From the main workspace: `abandon -r writer@`, then `update-stale` | `abandon` exit 0, `update-stale` exit 255. The new `@` is again a conflict. Still stale. | Both exit 0. Works, shows `left`. |
| From the main workspace: `new writer@`, fix `f.txt`, `squash`, then `update-stale` | All exit 0. Works, shows `resolved`. | The same |
| From the main workspace: `undo`, then look in the projection | Not run | `undo` exit 0. Works, shows `right`. |

What this means: the projection keeps serving the old tree, and `update-stale`
and `undo` in the projection do not get it out. Three ways out worked for both
triggers: `op restore` to the operation before the trigger, which takes the
change back; resolving the conflict from the main workspace, which keeps it; and
`new A` with `update-stale`, which moves `@` to a new commit on A. After a
rebase, `undo` from the main workspace also worked. After the rebase, `abandon` works but gives up the change of
`writer`.

## Overlay after its base is rewritten or hidden

Commit: b01752aa3c9edc0bb88269ea303606778fb7a646
Run: https://github.com/o2alexanderfedin/slicevcs/actions/runs/53165160311

Script: `tests/contract_overlay_rewrite.sh`. Formats 5 and 6 gave the same
values.

Setup: a pooled store with a bookmark `keep` on the base commit, an overlay
bound to `keep`, and one staged edit of `f.txt`.

| Step | Observed |
| --- | --- |
| Control: no change, then `overlay-read` and `overlay-publish` | Reads `staged`. Publish exit 0, and `keep` moves. |
| `describe` of the base | The old base is hidden and `keep` names another commit. Read and publish exit 1: the commit is not reachable from the current heads. |
| `abandon` of the base | The old base is hidden and `keep` is deleted. Read and publish exit 1, the same message. |
| One unrelated commit | The base is visible and `keep` did not move. Read shows `staged`. Publish exit 1: `Stale publication operation`. |
| `describe`, then `undo` | The same as after the unrelated commit. |
| Staged bytes under `records/`, in all cases above | Present |
| Way out: `bookmark create hold -r <old base>` | In all four changes: read shows `staged`, publish exit 1, `Stale publication operation`. |
| Way out: `op restore <operation before>` | In all four changes: the base is visible, `keep` names it, read shows `staged`, publish exit 1, `Stale publication operation`. |
| After `hold`: copy the file out with `overlay-read`, then `overlay-init`, `overlay-put` and `overlay-publish` on a new overlay | All exit 0. The published file is `staged`. After `abandon`, `keep` is gone, so the new overlay was bound to `hold`. |
| Commands that list staged paths | None. The help lists `overlay-delete`, `overlay-init`, `overlay-publish`, `overlay-put` and `overlay-read`. |

What this means: any later operation stops the publication of an overlay, also
one that does not touch its base. Neither `hold` nor `op restore` lets the same
overlay publish. The way that worked is to make the old base visible, copy each
staged file out and stage it again on a new overlay. The user must know the
staged paths. A staged entry is a whole file, so compare it with the new head
before you publish; a new head that changed the same file was not run.

## Mirror after undo

Commit: b01752aa3c9edc0bb88269ea303606778fb7a646
Run: https://github.com/o2alexanderfedin/slicevcs/actions/runs/53165160311

Script: `tests/contract_mirror_undo.sh`. Plain and packed trees gave the same
values. Mode `full`, local destination.

Setup: commits `a` and `b`, with `main` moved from `a` to `b` and synced after
each. `undo` then takes back the move of `main`.

| Step | Observed |
| --- | --- |
| `undo` | Exit 0. It undid the `point bookmark main` operation. |
| `bookmark list` | `main` is at `a` |
| `mirror status` | Exit 0, state `configured`. It does not show a failure. |
| `mirror sync` | Exit 1, `Git ref would need a rewrite; disable or reconfigure explicitly` |
| `mirror worker --once` | Exit 0, state `permanent`, message that the ref would need a rewrite |
| `mirror outbox` | Intent state `permanent` |
| Git `main`, and the map file | Still at `b`, not moved. The map has `b` as published and nothing pending. |
| Way out: `redo`, then sync and worker | All exit 0. `main` is at `b`, sync says `unchanged`, worker and outbox say `synced`. |
| Way out: `mirror disable`, `configure` a new destination, `enable`, `sync` | All exit 0. The new Git `main` is at `a`. The old one stays at `b`. Worker and outbox say `synced`. |

What this means: the mirror never moved the Git ref backwards. If the undo was
a mistake, `redo` brings the mirror back. To keep the undo, configure a new
destination; the old one keeps the old history.

## Interrupted rebase

Commit: b01752aa3c9edc0bb88269ea303606778fb7a646
Run: https://github.com/o2alexanderfedin/slicevcs/actions/runs/53165160311

Script: `tests/contract_interrupted_rebase.sh`, format 1.

Setup: commits A (`a.txt`) and B (`b.txt`) beside each other above a base, and
`@` is C (`c.txt`) on B. `rebase -s B -d A --ignore-working-copy` publishes the
operation and does not update the working copy. The projection with a staged
edit also has `d.txt`, staged and not yet snapshotted.

| Step | On-disk workspace | Projection | Projection with a staged edit |
| --- | --- | --- | --- |
| The rebase | Exit 0, one operation head | The same | The same |
| Files right after it | On disk: `b.txt`, `base.txt`, `c.txt` | `project-read` gets `c.txt`, not `a.txt` | The same |
| `status` | Exit 1, stale | The same | The same |
| `workspace update-stale` | Exit 0 | Exit 0 | Exit 0, `Concurrent modification detected` |
| `status` after it | Exit 0 | Exit 0 | Exit 0 |
| Files of `@` | `a.txt`, `b.txt`, `base.txt`, `c.txt` | The same | The same. No `d.txt`. |
| `divergent()` commits, operation heads | 0, 1 | 0, 1 | 2, 1 |
| `project-read d.txt`, `project-overlay-status` | | No staged edit | Before the rebase: `staged`. After `update-stale`: exit 1, and no staged edit. |
| Commits that hold `d.txt` | | | 1, not `@` |
| `file show -r <that commit> d.txt` | | | `staged` |
| `restore --from <that commit> d.txt` | | | Exit 0. `project-read d.txt` shows `staged`, and `@` has `d.txt` again. |

### Real process kill

Both kills ran, with `strace`, in on-disk workspaces. These are the
`KILL_ATTEMPT` lines of the run. They are not compared with the expected file.

| Step | Between the two writes of the operation head | After publication, during the working-copy update |
| --- | --- | --- |
| Command and kill point | `rebase -s B -d A`, killed at the removal of the old head file | `rebase -r @ -d A`, killed at the removal of `b.txt` |
| After the kill | Two operation heads. Files on disk unchanged. | Operation published, one head. `a.txt` is already on disk, `b.txt` is still there. |
| `ref-state` | Exit 1, `Multiple or missing operation heads; publication refused` | Exit 0 |
| `status` | Exit 1, stale. It merged the two heads. | Exit 1, stale |
| `ref-state` again | Exit 0 | Not run |
| `workspace update-stale` | Exit 0 | Exit 0, `Concurrent modification detected` |
| At the end | `@` has `a.txt`, `b.txt`, `base.txt`, `c.txt`. No divergent commit. | `@` has `a.txt`, `base.txt`, `c.txt`. Two divergent commits: `@` changes `c.txt`, the other one changes `a.txt` and `c.txt`. |

What this means: `workspace update-stale` got every case back to a working
state, and no committed file was lost. It saves what it finds in the old working
copy first. With a staged edit, or with files that were updated only in part,
that becomes a second commit of the same change. Look at `divergent()` after an
interrupted command before you abandon anything. Power loss was not run.

## Five merge cases

Commit: b01752aa3c9edc0bb88269ea303606778fb7a646
Run: https://github.com/o2alexanderfedin/slicevcs/actions/runs/53165160311

Script: `tests/contract_merge_cases.sh`. On-disk workspaces. Store formats 1, 4,
5 and 6 gave the same values.

| Step | Observed |
| --- | --- |
| Two sides edit separate lines of a file with NUL bytes, then `new A B` | No conflict. The file has both edits. |
| A renames `x` to `y`, B deletes `x` | No conflict. `y` stays, `x` is gone. |
| A renames `x` to `y`, B renames `x` to `z` | No conflict. Both `y` and `z` exist. |
| A renames `x` to `y`, B edits `x` | Conflict. `x` has conflict markers, and `y` has the text without the edit. |
| `describe` of a commit with a bookmark, no remotes | Exit 0, not refused. The bookmark moves to the new commit and the old one is hidden. |

What this means: these are the upstream Jujutsu results, on all four formats.
The first three are what SliceVCS does now, and they are not safe enough: a
binary file can get bytes that neither side wrote. Phase 3 changes them: MERG-01
for the binary file, MERG-02 for rename/delete and MERG-03 for rename/rename.
Local rewrites stay allowed; the decision is to add a warning and to guard
publication and the mirror.

## Conflict markers in a projected mount

Commit: c060d7ae843d8faa1115725934aa507bab44336d
Run: https://github.com/o2alexanderfedin/slicevcs/actions/runs/53161787337

This is a throwaway prototype on the branch `experiment/conflict-markers`. It is
not merged, so `mount-revision` still refuses a conflicted commit. The prototype
serves the text that the Jujutsu functions of the on-disk working copy produce,
and keeps it in memory. It has no marker code of its own.

Script on that branch: `tests/contract_marker_prototype.sh`. An `init-slice`
workspace made a commit with a two-sided conflict in `small.txt` (189 bytes with
markers) and `sub/large.txt` (205,072 bytes with markers), and a clean
`clean.txt`. The marker style was the default, `diff`. That commit was then
mounted with real FUSE.

| Criterion | Observed | Result |
| --- | --- | --- |
| 1. `stat` size equals the bytes read, and a partial read matches the full read | `small.txt`: 189 and 189, partial read at offset 5. `sub/large.txt`: 205,072 and 205,072, partial read at offset 150,000. | pass |
| 2. Same bytes as the files that the on-disk workspace wrote | `cmp` exit 0 for `small.txt`, `sub/large.txt` and `clean.txt`. | pass |
| 3. `cat`, `grep` and `sha256sum` work | Exit 0 for all three files. `grep` found the opening marker in both conflicted files. | pass |

Parse-back, reported apart from the verdict: the unit test
`prototype_markers_parse_back` passed
(https://github.com/o2alexanderfedin/slicevcs/actions/runs/53161787331). Text
with markers that was not edited stayed the same conflict. Text with the marked
block replaced by one line became one resolved file with exactly those bytes.
The test calls `update_from_content` directly, not through a mount.

Not run: other marker styles, more than two sides, binary files, executable
files, CRLF line ends, and conflicts that are not between files. The prototype
refuses the last kind.

Conflict markers practical: yes

Scope of this verdict: a fixed read-only mount only (mount-revision).

Phase 3 must still prove:

- `select()` in `projection.rs` refuses a conflicted commit today, so a projected
  workspace cannot have one as its `@`. That refusal must go, and
  `projection.json` must be able to hold the state.
- The markers in a writable mount, and a refresh when the operation changes while it is mounted.
- staged edits: an edit of a file with markers becomes a resolved file or stays a
  conflict, and is not lost.

Design notes for Phase 3:

- The size needs all sides of a conflict in memory at the first `stat`.
- The product must use the tree terms and labels as the key, not the path.
- The bytes depend on the marker style.

Open for the Phase 3 discussion: which marker style a projected workspace uses.
