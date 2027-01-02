---
phase: 02-status-and-diff
plan: 02
subsystem: cli
tags: [renames, copy-records, jujutsu-backend, writable-projection, merge]

requires:
  - phase: 02-status-and-diff
    provides: "Plan 01: the staged view of `status` and `diff`, and the `tree_copy_records` stub"
provides:
  - "One tree walk and one pairing function in `renames.rs`, in Git's order"
  - "Exact renames in `status`, `diff`, `log` and `show`, for committed and staged changes"
  - "A merge rule that hides no removed path"
affects: [02-03 diff-revisions v2, phase 3 merge]

actuals:
  tokens: 10379
  tasks: 3
  commits: 3
plan_head_before: 59d66b568e607b48151093611e828377893a4433
plan_head_after: e6a1bb2bc051ad66aa323593b335f48e0e435745

tech-stack:
  added: []
  patterns:
    - Copy records are computed on each read from content IDs and are never saved
    - A passed limit or an unresolved tree gives no records, not an error

key-files:
  created:
    - crates/slicevcs-cli/src/renames.rs
    - tests/renames.sh
  modified:
    - crates/slicevcs-cli/src/backend.rs
    - crates/slicevcs-cli/src/projection.rs
    - crates/slicevcs-cli/src/metadata_diff.rs
    - crates/slicevcs-cli/src/main.rs
    - tests/writable_projection.sh
    - scripts/ci/native-ignore-hosted-fixtures.sh
    - .github/workflows/native-ignore.yml

key-decisions:
  - "The empty content ID comes from `content::put_all` of no bytes into a chunk store in RAM, computed once for each process"
  - "A merge compared with a parent pairs only changes that every parent has; for an added path, no entry and a folder both count as no file"

requirements-completed: []

coverage:
  - id: D1
    description: "A moved file or symlink is one rename in `status`, `diff`, `log` and `show`"
    requirement: DIFF-01
    verification:
      - kind: unit
        ref: "renames::tests (7 tests), run 53255154688"
        status: pass
      - kind: e2e
        ref: "tests/renames.sh RENAMES_PASS packed=0 and 1, run 53255154696"
        status: pass
    human_judgment: false
  - id: D2
    description: "Merges, several heads, unrelated parents, conflicts and limits hide no removed path"
    requirement: DIFF-01
    verification:
      - kind: unit
        ref: "backend rename_tests (4 tests), run 53255154688"
        status: pass
      - kind: e2e
        ref: "tests/renames.sh MERGE_RENAMES_PASS packed=0 and 1, run 53255154696"
        status: pass
    human_judgment: false
  - id: D3
    description: "A rename of staged files is shown as a rename, and the staged edits stay"
    requirement: DIFF-01
    verification:
      - kind: e2e
        ref: "tests/writable_projection.sh STAGED_RENAME_PASS packed=0 and 1, run 53255154696"
        status: pass
    human_judgment: false

duration: 39min
completed: 2027-01-01
status: complete
---

# Phase 2 Plan 02: Exact renames Summary

**A file or symlink that moved without a content change is one rename in `status`, `diff`, `log` and `show`, in Git's pairing order, also for staged edits.**

DIFF-01 is not complete yet. Plan 02-03 adds `diff-revisions`.

## Performance

- **Duration:** about 39 min
- **Started:** 2027-01-02T05:12:23Z
- **Completed:** 2027-01-02T05:51:00Z
- **Tasks:** 3 of 3
- **Files changed:** 9 in the three task commits

## Accomplishments

- `renames.rs` has `collect` (a walk over two trees with limits) and `pair` (the rule). Plan 02-03 and Phase 3 use the same two functions.
- `SliceBackend` returns copy records. It reads no file content and saves nothing.
- A merge gives each parent the same records, of paths that are removed or added against every parent.
- A projected workspace compares the two root trees, so staged renames look like committed ones.
- The draft pull request text tells what is done: https://github.com/o2alexanderfedin/slicevcs/pull/112
- Entry 1 in `.planning/WINDOWS.md` (the `tree_copy_records` stub) is marked as fixed.

## Task Commits

1. **Task 1: exact rename for commits with one parent** - `df207df` (feat)
2. **Task 2: merges, conflicts and limits** - `31fa925` (feat)
3. **Task 3: renames in staged edits** - `e6a1bb2` (feat)

## Empty content ID

The method is `content::put_all` of no bytes into `ChunkStore::in_memory()`. It is computed once for each process. The content contract asserts that `empty_file_id()` is equal to the ID of a saved file of 0 bytes. This assertion passed for the fake and for store formats 1, 4, 5 and 6 (run 53255154688). The fallback from the plan was not needed.

## Hosted runs

Each of the three pushes passed all five workflows. Runs of the last push (`e6a1bb2`):

| Workflow | Run |
|----------|-----|
| Rust tests | 53255154688 |
| Native workspace ignore | 53255154696 |
| Contract on Linux | 53255154690 |
| Native Git mirror fixture | 53255154763 |
| GitFlow | 53255154716 |

`tests/contract_expected.txt`, `Cargo.toml`, `Cargo.lock` and the Jujutsu patch did not change.

## Decisions Made

None beyond the plan. See `key-decisions`.

## Deviations from Plan

No bug needed a fix.

- The commit messages name Claude Sonnet 5.6, the model that did the work. The plan says Claude Opus 5.6.
- No test was seen to fail first. Builds run only on hosted runners, so each task has one commit with tests and code.
- Task 2 also changed `renames.rs` (`Change::agrees`, used by the merge rule).
- There is one more unit test than the plan names: `collect_counts_and_limits`.
- The pull request text changed, because it said that SliceVCS returns no copy records.
- DIFF-01 is not marked as complete in REQUIREMENTS.md, although the plan lists it. `diff-revisions` comes in Plan 02-03.

## Issues Encountered

None.

## Known Stubs

None.

## Not proved

- The cost on a large repository is not measured. The rename search walks the changed trees one more time than the display. The first commit walks its whole tree. A merge is compared with every parent, and this repeats for each parent that asks.
- No real command ran past a limit. Unit tests cover the three limits in `collect`, and the depth limit in `get_copy_records`.
- `diff --from PARENT --to MERGE` can show an add and a removal where Git shows a rename. No test runs this form. Plan 02-03 documents the limit.
- A staged move of a symlink was not tested. Staged edits change regular files only.
- `release-qualification.yml` does not run on this pull request.
- A file that becomes a folder with the same bytes inside, and the reverse, is tested in `collect` and `pair` only. No command showed it. The pinned Jujutsu source says that a path below a file is absent, so the display shows a rename. This was read in the source, not run.
- `tests/renames.sh` uses standalone stores only. Pooled stores (formats 5 and 6) have only the assertion on the empty content ID.
- This plan has no comparison with a real Git repository. The order is checked against the results in 02-RESEARCH.md. Plan 02-03 adds the Git run.
- No test has a merge with three or more parents, or passes paths to `get_copy_records`. The command line does not pass paths.

## User Setup Required

None.

## Next Phase Readiness

Plan 02-03 can call `renames::collect` and `renames::pair`. `Counts` is in `renames.rs` already. `CollectError::Limit` does not say which limit was passed.

---
*Phase: 02-status-and-diff*
*Completed: 2027-01-01*

## Self-Check: PASSED

The three task commits are ancestors of HEAD and the created files exist.
