---
phase: 01-contract
plan: 07
subsystem: docs
tags: [contract, decision-record, saved-formats, migration, rollback]

requires:
  - phase: 01-contract plan 02
    provides: The verdict on conflict markers
  - phase: 01-contract plan 03
    provides: Observed Linux results of the risky cases and merge cases
  - phase: 01-contract plan 04
    provides: The content contract suite
  - phase: 01-contract plan 05
    provides: Unit refusal tests for saved formats
  - phase: 01-contract plan 06
    provides: Command-line refusal checks
provides:
  - docs/design/storage-and-vcs-contract.md, the decision record with a table of 25 saved formats
  - A link to the record from docs/architecture.md
  - Draft PR 105 with new text and green checks
affects: [phase-2-diff, phase-3-merge, phase-4-recovery, phase-5-mirror]

estimate:
  tokens: 45000
actuals:
  tokens: 4234
  tasks: 2
  commits: 2
commits: 2
plan_head_before: 1a171862778944a5f0a89190060efc8d109779a7
plan_head_after: e2c6583920398c938ccd6a39a2b5ef32a2b236fc

tech-stack:
  added: []
  patterns:
    - "Each rule in the record is marked Today or Phase N, with a test, a result or 'read in the code'"

key-files:
  created:
    - docs/design/storage-and-vcs-contract.md
  modified:
    - docs/architecture.md

key-decisions:
  - "The storage and VCS contract is docs/design/storage-and-vcs-contract.md; a new saved format version needs a failure, migration and rollback rule there first"
  - "The Migration and Rollback text for each format is proposed and waits for the user's check"

patterns-established:
  - "A new saved format gets a row in the Saved formats table"

requirements-completed: [CONT-03, CONT-06]

coverage:
  - id: D1
    description: "The record holds rules for revision, workspace, conflict, publication, durability and the file model limits"
    requirement: "CONT-03"
    verification:
      - kind: other
        ref: "grep of the eight headings and 31 names in the record (Task 1 verify 1 and 2), exit 0"
        status: pass
    human_judgment: true
    rationale: "Only the user can confirm that the rules are what they decided."
  - id: D2
    description: "Each of the 25 saved formats has a failure, migration and rollback rule, and names evidence or says not verified"
    requirement: "CONT-06"
    verification:
      - kind: other
        ref: "Task 1 verify 3, 25 rows, exit 0"
        status: pass
    human_judgment: true
    rationale: "The Migration and Rollback text was not seen by the user before."
  - id: D3
    description: "The architecture document links the record, and all checks of the draft PR pass"
    requirement: "CONT-03"
    verification:
      - kind: integration
        ref: "gh pr checks at e2c6583: runs 53178226877, 53178226918, 53178226909, 53178226916"
        status: pass
    human_judgment: false

duration: 11min
completed: 2027-01-01
status: complete
---

# Phase 1 Plan 07: Decision record Summary

**One short record now gives the revision, workspace, conflict, publication and durability rules, the limits of the file model, and a failure, migration and rollback rule for 25 saved formats.**

## Performance

- **Duration:** about 11 min from the first edit. The reading before it is not counted.
- **Started:** 2027-01-01T18:06:53Z
- **Completed:** 2027-01-01T18:18:11Z
- **Tasks:** 2
- **Files:** 1 new, 1 changed

## Task Commits

1. **Task 1: decision record** - `84b701b`, amended to `e82104a` before the first push (docs)
2. **Task 2: link** - `e2c6583` (docs)

## Hosted Runs

Commit `e2c6583`, the head of draft PR https://github.com/o2alexanderfedin/slicevcs/pull/105:

| Workflow | Run | Result |
| --- | --- | --- |
| Rust tests | [53178226877](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53178226877) | passed, 2 min 10 s |
| Contract on Linux | [53178226918](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53178226918) | passed, 4 min 5 s, six `CONTRACT_PASS` lines |
| Native Git mirror fixture | [53178226909](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53178226909) | passed, 7 min 52 s |
| GitFlow | [53178226916](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53178226916) | passed |

The first push (`e82104a`) also sent the two local commits of plan 01-06. The second push replaced its runs.

## Verification

- Task 1, on `e82104a`: all four verify commands exit 0. The table has 25 rows.
- Task 2, on `e2c6583`: the link count is 1; no broken link, user path or address; HEAD, the pushed branch and the PR head are the same; all checks pass and the three workflows ran.
- The PR is a draft and open. The change in `docs/architecture.md` is one paragraph.
- The 18 test names that the record cites show `ok` in run 53172390696.

## Human check, still open

Task 1 asks the user to read the record once at the end of the phase: compare the rules with the decisions in `01-CONTEXT.md`, and read the Failure, Migration and Rollback columns. It was not done.

## Decisions Made

See `key-decisions`.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Bug] The proposed rollback rule for mirror files was too wide**
- **Found during:** Task 1
- **Issue:** RESEARCH proposed "writing version, or configure a new destination" for the policy, map, outbox, remote journal and scratch. From the code, only the map is in the destination. The other files are in the repository and are read again with a new destination.
- **Fix:** Only the map row offers a new destination. This was read in the code, not tested.
- **Commit:** `e82104a`

**2. [Rule 1 - Bug] One extended tree format was in the wrong place**
- **Found during:** Task 1
- **Issue:** RESEARCH puts `SLICE-PACKED-BINARY-TREE-V1` in `store/trees/`. The code writes it inside `packed-tree-data`. No test changes its name.
- **Fix:** The row gives the right place and says "not verified" for an unknown name.
- **Commit:** `e82104a`

### Other

- The record also says that an extra field in a receipt or in the import manifest is accepted (read in the code).
- Two open questions were added: the refusal of the known exceptions, and the check of the Migration and Rollback text.
- The title of PR 105 changed too, not only its text.
- `CONT-05` was marked complete with `CONT-03` and `CONT-06`. Plan 06 left it open because it expected plan 07 to list it, but plan 07 does not. Plans 05 and 06 show the behavior. Clearer refusal text stays an open question.
- One file of the pinned Jujutsu source (`simple_backend.rs`) was read from GitHub, to check the tree reader. Its `read_tree` does not compare the hash.
- The commit trailer is `Claude Opus 5.6`, as the plan says. The executor model was Claude Sonnet 5.6.

## Issues Encountered

Two sentences in the pushed record say more than the evidence shows. Correct them with the next push:

- Workspace: "selecting another commit while a projection has staged edits is refused". This is the guard in `select`, read in the code. In the observed `update-stale` with a staged edit (exit 0), the command was not refused, and the edit went into a divergent commit.
- Saved formats, "Known exceptions": it says that a plain tree file with another first byte is not refused. The code shows only that the content hash is not compared. A decode error is still possible. The table cell is correct.

Tool results: `state.update-progress` was skipped again (`phase scope is unscoped`), so STATE.md still shows 0%. The ROADMAP progress row shows "In Progress" with 7/7 plans.

## Not Verified

- In the table: the chunk store `SFM1` row; commits, trees, symlinks, conflicts, operation store, operation heads and index; the size limit of `projection.json`; an unknown packed tree record name; `metadata.bin` and `INCOMPLETE`.
- Rules that were read in the code only: refusal of staged edits on a change of commit; the conflict checks of `publish-ref`, `overlay-publish` and `mirror sync`; fixed merge settings are not in place today; `mount-revision` refusal; fast-forward in `publish-ref`; the normal push of the remote transport; content sync before the ID; the block of `util gc` and `operation abandon`.
- The file model limits were not run on SliceVCS.

## Next Phase Readiness

- The plans of Phase 1 are done. The user check above and the confirmation of the Migration and Rollback text are open.
- Merge #103 before #105.
- The SUMMARY and state commit is local and is not pushed.

---
*Phase: 01-contract*
*Completed: 2027-01-01*

## Self-Check: PASSED

The record, the changed document and the two task commits were found.
