---
phase: 01-contract
plan: 04
subsystem: testing
tags: [rust, slicefs, content-store, fake, contract]

requires:
  - phase: 01-contract plan 01
    provides: Hosted Rust tests and the contract run on pull requests
  - phase: 01-contract plan 03
    provides: Pinned Linux results that show no change in behavior
provides:
  - Crate-private Content, ContentWriter and ContentReader traits between the backend and SliceFS
  - In-memory fake content store, in test builds only
  - One contract suite for the fake and for SliceFS store formats 1, 4, 5 and 6
affects: [01-contract, phase-3-merge, phase-4-recovery]

estimate:
  tokens: 70000
actuals:
  tokens: 6787
  tasks: 2
  commits: 2
commits: 2
plan_head_before: d8055d305a14d10f407c78c457dbbe74d3ed9f2e
plan_head_after: 3fc922de2a2f000b57aa0356f46691233325d4a4

tech-stack:
  added: []
  patterns:
    - "SliceBackend reads and writes file content only through the Content trait; projection and retention ask chunks() for the store itself"

key-files:
  created: []
  modified:
    - crates/slicevcs-cli/src/backend.rs
    - crates/slicevcs-cli/src/packed_trees.rs
    - crates/slicevcs-cli/src/projection.rs
    - crates/slicevcs-cli/src/retention.rs

key-decisions:
  - "ContentWriter::finish syncs the chunk store before it returns an ID"
  - "Formats 5 and 6 have no fake test, because they differ only in pool location and lease"

patterns-established:
  - "A store rule that both stores must keep goes in content_contract::suite"

requirements-completed: [CONT-02, CONT-04]

coverage:
  - id: D1
    description: "The backend uses SliceFS content only through the private interface, with no change in behavior"
    requirement: "CONT-04"
    verification:
      - kind: unit
        ref: "backend::readonly_pool_tests::direct_front_readers_reject_all_mutating_paths_and_keep_lease, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53168200034"
        status: pass
      - kind: e2e
        ref: "https://github.com/o2alexanderfedin/slicevcs/actions/runs/53168200049"
        status: pass
    human_judgment: false
  - id: D2
    description: "One contract suite passes on the fake (plain and packed trees) and on SliceFS formats 1, 4, 5 and 6"
    requirement: "CONT-04"
    verification:
      - kind: unit
        ref: "backend::content_contract, six tests, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53169968872"
        status: pass
    human_judgment: false
  - id: D3
    description: "The suite passes with 8 test threads and with 1 test thread"
    requirement: "CONT-04"
    verification:
      - kind: integration
        ref: "https://github.com/o2alexanderfedin/slicevcs/actions/runs/53169969047"
        status: pass
    human_judgment: false
  - id: D4
    description: "A change under crates/ on a pull request runs the hosted Rust tests"
    requirement: "CONT-02"
    verification:
      - kind: integration
        ref: "gh pr checks feature/6-contract at 3fc922d, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53169968872"
        status: pass
    human_judgment: false

duration: 27min
completed: 2027-01-01
status: complete
---

# Phase 1 Plan 04: Content interface and shared contract suite Summary

**A private content interface now sits between the backend and SliceFS, and one contract suite passes on an in-memory fake and on real SliceFS formats 1, 4, 5 and 6.**

## Performance

- **Duration:** about 27 min
- **Started:** 2027-01-01T16:42:46Z
- **Completed:** 2027-01-01T17:10:16Z
- **Tasks:** 2
- **Files modified:** 4

## Accomplishments

- `SliceBackend` holds `content: Arc<dyn Content>` in place of the chunk store, before the pool lease. `StreamReader` holds one boxed reader before its guards.
- `ContentWriter::finish` syncs the chunk store before it returns an ID.
- The unused chunk store argument of the packed tree arena is gone.
- The fake and the suite are in `#[cfg(test)] mod content_contract`.
- `Cargo.toml` and `Cargo.lock` did not change. No stored data and no error text changed.

## Suite results

| Test | Content | Trees | Result |
| --- | --- | --- | --- |
| `fake_plain` | in memory | plain | pass |
| `fake_packed` | in memory | packed | pass |
| `slicefs_format_1` | SliceFS | plain | pass |
| `slicefs_format_4` | SliceFS | packed | pass |
| `slicefs_format_5` | SliceFS, pool | plain | pass |
| `slicefs_format_6` | SliceFS, pool | packed | pass |

Each test writes files of 0 bytes, 1 byte, 64 KiB + 1, 1 MiB + 1 and 3 MiB, and a copy of the 64 KiB + 1 file with one bit changed. It also writes the empty tree, a folder with one executable file, a root tree with a file, a symlink and that folder, and a commit.

## Test time

The binary suite in `Rust tests`:

| Commit | Tests | Finished in |
| --- | --- | --- |
| Task 1, `e89c631` | 40 | 0.04 s |
| Task 2, `3fc922d` | 46 | 0.52 s |

The growth is 0.48 s (limit 5 s). In the mirror workflow, the 41 runs of the suite took 0.77 s to 2.08 s each.

## Task Commits

1. **Task 1: content interface** - `e89c631` (feat)
2. **Task 2: fake and shared suite** - `3fc922d` (test)

## Hosted Runs

| Commit | Rust tests | Contract on Linux | Native Git mirror |
| --- | --- | --- | --- |
| `e89c631` | [53168200034](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53168200034) passed | [53168200049](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53168200049) passed | [53168200096](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53168200096) passed |
| `3fc922d` | [53169968872](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53169968872) passed | [53169968879](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53169968879) passed | [53169969047](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53169969047) passed |

The push of `e89c631` also sent the four local commits of plan 01-03.

## Verification

- The five hosted-run verify commands exit 0. Each ran while HEAD was the pushed commit.
- The two Task 1 counts are as expected: `content: Arc<dyn Content>` 1, `_chunks:&ChunkStore` 0 (`grep -c` exits 1 for a count of 0).
- The contract run compared its `RESULT` lines with `tests/contract_expected.txt` and passed. The file did not change.

## Decisions Made

See `key-decisions`.

## Deviations from Plan

No auto-fixed issues. One note: the commit trailer is `Claude Opus 5.6`, as the plan says. The executor model was Claude Sonnet 5.6.

## Issues Encountered

- `state.update-progress` was skipped by the tool again (`phase scope is unscoped`), so STATE.md still shows 0% with 4 of 7 plans done.

## Not Verified

- Durability after a crash or power loss. The suite opens a store again after a normal drop, so it would not necessarily find a missing `sync`. The order "sync, then return the ID" was checked by reading the code.
- A failed `sync` or a failed content write.
- Git submodule entries in trees, which the suite does not write (`SimpleBackend` cannot store them).
- The fake replaces only file content. Trees, symlinks and commits in the fake tests are still on disk.
- Projection refresh and retention still use the chunk store directly. Their error for a store without one cannot happen in a product build.
- Only Ubuntu 24.04 was run.

## Next Phase Readiness

- Ready for 01-05.
- The SUMMARY and state commits are local. The next plan pushes them.

---
*Phase: 01-contract*
*Completed: 2027-01-01*

## Self-Check: PASSED

The four changed files, the SUMMARY and the two task commits were found.
