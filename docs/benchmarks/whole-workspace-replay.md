# Whole-workspace replay validation

This test follows the design goal that source, build scripts, vendored and
locked dependencies, test inputs and compiled/generated outputs belong in a
single immutable revision. It is a new qualification fixture, not a measured
result.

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
projection. The corrected qualification remains pending.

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
