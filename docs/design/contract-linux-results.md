# Contract results on Linux

These are observed results on hosted Ubuntu 24.04 with synthetic data. They
describe what SliceVCS does now, not what it should do.
`tests/contract_expected.txt` keeps the stable part, and the
`Contract on Linux` workflow fails when a result changes.

## Conflict in a projected workspace

Commit: 5ca46feda91f849c59ef50ffcbddd69569fec933
Run: https://github.com/o2alexanderfedin/slicevcs/actions/runs/53159666509

Script: `tests/contract_conflict_projection.sh`.

| Step | Observed |
| --- | --- |
| Setup | An `init-slice` store. Commits A and B change the same line of `f.txt` in different ways. A writable projected workspace is on a new commit above their base, with a real FUSE mount. |
| Before the trigger | `project-read f.txt` and the mounted file show `base`. `projection.json` is version 2 and names the current operation. |
| `new A B` in the projection | Exit 255: `Internal error: Failed to check out commit`, caused by `unresolved root: projection supports resolved trees only`. |
| Repository after the command | The current operation is a new one. `@` of the workspace has a conflict. |
| `projection.json` after the command | Still version 2, with the same tree and operation as before the trigger. |
| `status` | Exit 1: `The working copy is stale`, with the hint to run `jj workspace update-stale`. |
| `project-read f.txt` | Exit 0, shows `base`. |
| Mounted `f.txt` | Exit 0, shows `base`. |

Not run yet: a rebase from another workspace as the trigger, packed trees, and
ways to leave the stale state.

Run time on that commit: `Contract on Linux` 1 min 58 s, `Rust tests` 2 min 27 s.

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
