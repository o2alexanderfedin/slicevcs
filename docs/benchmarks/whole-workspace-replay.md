# Whole-workspace replay validation

This test follows the design goal that source, build scripts, vendored and
locked dependencies, test inputs and compiled/generated outputs belong in a
single immutable revision. The corrected fixture passed on 2026-12-29 UTC.

`tests/whole_workspace_replay.sh` creates the A and B fixtures once:
a tiny statically linked C executable, a vendored header and its SHA-256
lock, a build script, an independently versioned runtime configuration,
an 8 MiB generated binary with a duplicate, and a symlink. A returns exit
17 with an incorrect value; B returns zero with the corrected value. A and
B intentionally have distinct binary and input hashes. The build is done
before either VCS captures the tree. A static ELF still requires a compatible
Linux kernel and CPU, so this does not prove universal environment portability.

Native SliceVCS captures the real tree with its CLI, including files excluded
by .gitignore via Jujutsu file track --include-ignored. Git captures exactly
the same bytes using git add -f; the ordinary shared worktree baseline does
not duplicate the entire Git object database for each checkout. This is distinct
from importing Git's history into SliceVCS.

Replay A, B, A in separate processes; for native SliceVCS each run uses a
fresh, verified FUSE mount of the full immutable commit ID. For Git each run
uses a new detached shared worktree. A fresh network namespace is required
and the replay process receives an empty environment and no compiler on
PATH. Verify complete file sets, file modes, symlinks, SHA-256 content,
binary and input hashes, expected exit status and output; no cache hit or CLI
read is accepted as substitute for actual FUSE replay.

The VCS tracks the executable bit, not arbitrary POSIX permission metadata.
For this fixture, ordinary source/Git files must match exact 0644/0755
modes. The read-only native projection must independently match exact
0444/0555 modes and report a read-only mount. Loss of the executable bit
or unexpected mode, content, symlink or path differences still fails.
The first diagnostic reached actual revision A execution but failed the
original manifest check because it expected writable modes on a read-only
projection. The corrected qualification passed all six replays.

Record separately:

- Capture wall time (after common fixture preparation).
- Physical and apparent repository bytes, and Git after ordinary gc.
- Native mount-ready and Git checkout-ready elapsed times.
- Shared Git worktree allocated bytes, excluding the external shared object database.
- Fresh process replay time and actual results; manifest traversal not included
  in execution time.

These are diagnostics from one run, in fixed order, not apples-to-apples
cold-cache performance or a durability guarantee. Root switches, writable
overlays, full project build reproducibility and cross-repository pool isolation
remain separate gates. No user data or production systems are involved.

## Measured result (2026-12-29 UTC)

Qualified source revision `d768becb7c52493153162aec17308f5520dab903`, pinned Jujutsu and SliceFS dependencies,
locked optimized Linux x86_64 build on Mac Pro, actual isolated FUSE
mounts, eight unit tests and previous foundation/fixed revision gates passed.
All three native and all three ordinary Git worktree executions returned
17, 0, 17 respectively. Exact paths, SHA-256 bytes, symlinks and expected
modes verified at each replay; A's binary and runtime input hashes matched
on return to A and across both VCSs. Each process ran in a fresh network
namespace, with empty environment except deliberately invalid PATH.

| Two prepared revisions | Native SliceVCS v1 | Ordinary Git |
| --- | ---: | ---: |
| Capture A (s) | 0.174954 | 0.894160 |
| Capture B (s) | 0.094360 | 0.938520 |
| Total (s) | 0.269314 | 1.832680 |
| Repo allocated before Git gc (MiB) | 8.85 | 17.00 |
| Repo allocated after Git gc (MiB) | 8.85 (no gc) | 8.50 |
| Repo apparent after Git gc (MiB) | 8.55 (no gc) | 8.41 |
| Extra detached checkout per revision (MiB allocated) | no materialized tree | 16.91 |

| Sequence | Native mount-ready (ms) | Git checkout-ready (ms) | Native replay (ms) | Git replay (ms) | Exit code both |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 89.323 | 73.982 | 29.090 | 24.345 | 17 |
| B | 92.108 | 75.081 | 39.037 | 22.340 | 0 |
| A again | 91.238 | 60.669 | 32.064 | 21.907 | 17 |

Native capture was 6.80× faster in this single synthetic run, while the
packed Git repository was smaller and Git checkout/execution faster on
this small fixture. The mounted native tree did not create another
materialized checkout; the existing native and Git capture workspaces are
excluded from repository byte totals. The Git baseline uses one shared
object database and transient detached worktrees, not full clones.
No scaling/cold-cache/runtime reproducibility or production-durability
claim. Repeat with substantial real build trees and concurrent workspaces
before generalizing. See [complete measurement and matching hashes](whole-workspace-replay-2026-12-29.json).
