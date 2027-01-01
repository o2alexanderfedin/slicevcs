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
