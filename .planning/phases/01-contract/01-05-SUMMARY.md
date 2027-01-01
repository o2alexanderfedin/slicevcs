---
phase: 01-contract
plan: 05
subsystem: testing
tags: [rust, serde, saved-formats, refusal, mirror]

requires:
  - phase: 01-contract plan 01
    provides: Hosted Rust tests on pull requests
  - phase: 01-contract plan 04
    provides: The test layout of the backend and packed trees after the content interface
provides:
  - 16 refusal tests for pool, tree, workspace, checkpoint, mirror and pack pin formats
  - One test that shows an extra field in the mirror projection mode is ignored today
affects: [01-contract, plan-07-record, phase-5-mirror]

estimate:
  tokens: 50000
actuals:
  tokens: 4409
  tasks: 2
  commits: 2
commits: 2
plan_head_before: 236c62d23a32ab375c4d8ab5225f2546545603ed
plan_head_after: 697b43e1c8906ee08996309454f937e2e3622486

tech-stack:
  added: []
  patterns:
    - "A refusal test accepts the valid file first, changes one thing, checks the error text and compares the file bytes"

key-files:
  created: []
  modified:
    - crates/slicevcs-cli/src/pool.rs
    - crates/slicevcs-cli/src/packed_trees.rs
    - crates/slicevcs-cli/src/projection.rs
    - crates/slicevcs-cli/src/gitlink_tree.rs
    - crates/slicevcs-cli/src/guarded_refs/durable.rs
    - crates/slicevcs-cli/src/native_git.rs
    - crates/slicevcs-cli/src/native_git/remote.rs
    - crates/slicevcs-cli/src/native_git/worker.rs
    - crates/slicevcs-cli/src/native_git/projection_policy.rs
    - crates/slicevcs-cli/src/pack_pin.rs

key-decisions:
  - "An extra field next to the projection modes full and gitignore is ignored and not kept; a new field there needs a new mode name or schema"

patterns-established:
  - "Where a reader gives no error text, the test first shows that a plain rewrite of the file is accepted"

requirements-completed: [CONT-05, CONT-06]

coverage:
  - id: D1
    description: "Pool, tree, workspace and checkpoint readers refuse an unknown version or name and leave the file unchanged"
    requirement: "CONT-05"
    verification:
      - kind: unit
        ref: "seven refuses_unknown_ tests, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390696"
        status: pass
    human_judgment: false
  - id: D2
    description: "Mirror and pack pin readers refuse an unknown schema, mode or owner"
    requirement: "CONT-05"
    verification:
      - kind: unit
        ref: "nine refuses_unknown_ tests, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390696"
        status: pass
    human_judgment: false
  - id: D3
    description: "An extra field next to full or gitignore is read as that mode and is dropped at the next write"
    requirement: "CONT-06"
    verification:
      - kind: unit
        ref: "native_git::projection_policy::tests::extra_projection_field_is_ignored_today, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390696"
        status: pass
    human_judgment: false

duration: 12min
completed: 2027-01-01
status: complete
---

# Phase 1 Plan 05: Refusal tests for saved formats Summary

**16 unit tests show that the readers of saved state refuse an unknown version or name and leave the file unchanged, and one test shows the one input that is ignored.**

## Finding for the user

**An extra field next to the mirror projection mode `full` or `gitignore` is not refused.** For example, `{"mode":"full","future":1}` is read as `full`, and the next write does not keep the field. serde skips extra fields next to a mode that has no fields of its own, even with `deny_unknown_fields`. RESEARCH said that such a field is refused; that is not correct.

The mirror policy, the mirror map and the mirror outbox all store this value. A version that adds a field there needs a new mode name or a new schema number, or an older SliceVCS loses the field. The product did not change.

## Performance

- **Duration:** about 12 min from the first edit. The reading before it is not counted.
- **Started:** 2027-01-01T17:18:40Z
- **Completed:** 2027-01-01T17:29:44Z
- **Tasks:** 2
- **Files modified:** 10

## Accomplishments

- 16 new `refuses_unknown_` tests and `extra_projection_field_is_ignored_today` pass on the pushed commit.
- The binary test suite went from 46 to 62 tests, and the library suite from 18 to 19 (the checkpoint test).
- Product code, `Cargo.toml` and `Cargo.lock` did not change. `native_git/worker.rs` got its first test module. Outside test modules, its last line only got the missing final newline.

## Test results

| Test | What changes | Error text | Result |
| --- | --- | --- | --- |
| `refuses_unknown_pool_marker_version` | marker version 2 | unsupported pool marker | pass |
| `refuses_unknown_member_link_version` | repository link version 2 | invalid or relocated pool member | pass |
| `refuses_unknown_member_entry` | version 2 in the pool's member entry | repository member binding mismatch | pass |
| `refuses_unknown_arena_magic` | V3 in the index file, then in the data file | unknown tree arena file format | pass |
| `refuses_unknown_state_version_and_fields` | versions 0 and 3; one extra field | invalid projection state; unknown field | pass |
| `refuses_unknown_extended_tree_magic` | first byte `0xff`, name V2 | unknown extended tree format | pass |
| `refuses_unknown_checkpoint_version` | version 2 | none (`Rejected`) | pass |
| `refuses_unknown_mirror_policy_schema` | schema 2 | invalid mirror policy | pass |
| `refuses_unknown_mirror_map_schema` | schema 2 | mirror belongs to another native root | pass |
| `refuses_unknown_outbox_schema` | schema 2 | invalid mirror outbox record | pass |
| `refuses_unknown_remote_policy_schema` | schema 2 | invalid remote mirror policy | pass |
| `refuses_unknown_remote_journal_schema` | schema 2 | invalid remote receipt journal | pass |
| `refuses_unknown_transport_scratch` | another inode; extra field `schema` | unknown transport scratch; unknown field | pass |
| `refuses_unknown_worker_scratch` | schema 2 | unknown worker scratch | pass |
| `refuses_unknown_mirror_projection_mode` | mode `future`; extra field in mode `source` | unknown variant; unknown field | pass |
| `refuses_unknown_pin_owner` | schema 2 | pin scratch belongs to a different source depot | pass |
| `extra_projection_field_is_ignored_today` | extra field in `full` and `gitignore` | none: accepted | pass |

The two projection mode tests read a string, not a file.

## Task Commits

1. **Task 1: store, tree, workspace and checkpoint formats** - `33e28ae` (test)
2. **Task 2: mirror formats** - `697b43e` (test)

## Hosted Runs

Commit `697b43e`:

| Workflow | Run | Result |
| --- | --- | --- |
| Rust tests | [53172390696](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390696) | passed |
| Contract on Linux | [53172390844](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390844) | passed |
| Native Git mirror fixture | [53172390697](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390697) | passed |
| GitFlow | [53172390802](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53172390802) | passed |

The push also sent the three local commits of plan 01-04.

## Verification

- Task 1 count: 7 of 7 names.
- Task 2 verify command: exit 0 while HEAD was the pushed commit; 16 named tests and the ignored-field test show `ok`.
- The mirror run repeated the binary suite 40 more times: every total of that suite was 62 passed, 0 failed.

## Decisions Made

See `key-decisions`.

## Deviations from Plan

No auto-fixed issues. No product code change.

- `extra_projection_field_is_ignored_today` also checks that a new write does not keep the extra field. The threat register (T-01-19) names this loss.
- `requirements.mark-complete` was not run. `requirements-completed` copies the plan's IDs, but CONT-05 and CONT-06 stay open in REQUIREMENTS.md, because plans 06 and 07 also list them. Plans 01-01 and 01-03 did the same for CONT-01.
- The commit trailer is `Claude Opus 5.6`, as the plan says. The executor model was Claude Sonnet 5.6.

## Issues Encountered

- `state.update-progress` was skipped by the tool again (`phase scope is unscoped`), so STATE.md still shows 0% with 5 of 7 plans done.

## Not Verified

- A tree file with a first byte other than `0xff` is not a case for `gitlink_tree::read`: it returns "not mine", and Jujutsu's own tree reader decodes the file. In the pinned source that reader decodes protobuf and does not compare the content hash. No test here covers what it does with unknown data.
- These tests call the readers. They do not show what a command prints. Plan 06 covers the command line and the import manifest.
- `refuses_unknown_checkpoint_version` is in the library suite, so the 40 repeats of the mirror run do not include it.
- Only Ubuntu 24.04 was run.

## Next Phase Readiness

- Ready for 01-06.
- The SUMMARY and state commits are local. The next plan pushes them.

---
*Phase: 01-contract*
*Completed: 2027-01-01*

## Self-Check: PASSED

The ten changed files, the SUMMARY and the two task commits were found.
