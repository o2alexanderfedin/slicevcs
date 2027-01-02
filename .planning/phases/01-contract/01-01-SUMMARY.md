---
phase: 01-contract
plan: 01
subsystem: testing
tags: [github-actions, fuse, bash, projection, conflict]

requires: []
provides:
  - Hosted Rust tests on pull requests that change the crate or its build inputs
  - Hosted contract runs on real FUSE that compare RESULT lines with a saved file
  - tests/lib/contract.sh (observe, result, finish)
  - First observed result, a conflicted commit in a projected workspace
affects: [01-contract, phase-3-merge]

estimate:
  tokens: 45000
actuals:
  tokens: 3220
  tasks: 2
  commits: 4
commits: 4
plan_head_before: e9c6b964e4f20744977dff65d344e57a3f4b0e30
plan_head_after: f089ba073948357818ed067f941b5fefadb719aa

tech-stack:
  added: []
  patterns:
    - "Contract scripts observe and fail only on setup errors; tests/contract_expected.txt pins the RESULT lines"

key-files:
  created:
    - .github/workflows/rust-tests.yml
    - .github/workflows/contract-linux.yml
    - tests/lib/contract.sh
    - tests/contract_conflict_projection.sh
    - tests/contract_expected.txt
    - docs/design/contract-linux-results.md
  modified: []

key-decisions:
  - "The comparison with the expected file is its own step, so it also reports when a script fails"
  - "The first script reads the same values before the trigger as a control, and fails if they are not as expected"

patterns-established:
  - "RESULT <script> <key> <value>: short words and exit codes only"

requirements-completed: [CONT-01, CONT-02]

coverage:
  - id: D1
    description: "Hosted Rust tests run and pass on the pushed commit"
    requirement: "CONT-02"
    verification:
      - kind: integration
        ref: "https://github.com/o2alexanderfedin/slicevcs/actions/runs/53160097258"
        status: pass
    human_judgment: false
  - id: D2
    description: "The first contract script runs on real FUSE and matches the saved results"
    requirement: "CONT-01"
    verification:
      - kind: e2e
        ref: "tests/contract_conflict_projection.sh, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53160097183"
        status: pass
    human_judgment: false
  - id: D3
    description: "A changed contract result makes the hosted job fail"
    requirement: "CONT-01"
    verification:
      - kind: manual_procedural
        ref: "https://github.com/o2alexanderfedin/slicevcs/actions/runs/53159307794 failed at the comparison with no expected file"
        status: unknown
    human_judgment: true
    rationale: "The comparison step failed on a missing file. A changed value was not tried on a hosted run."
  - id: D4
    description: "Saved results in docs/design/contract-linux-results.md show only what was observed"
    requirement: "CONT-01"
    verification: []
    human_judgment: true
    rationale: "Each row must be compared with the run log by reading."
  - id: D5
    description: "A document-only push starts both workflows, and a newer push cancels the older runs"
    requirement: "CONT-02"
    verification:
      - kind: e2e
        ref: "cancelled runs 53160075355 and 53160075419, passed runs 53160097258 and 53160097183"
        status: pass
    human_judgment: false

duration: 11min
completed: 2027-01-01
status: complete
---

# Phase 1 Plan 01: Hosted loop and first Linux result Summary

**Hosted Rust tests and a real-FUSE contract run now work from a push; a conflicted commit in a projected workspace leaves the workspace stale while it still serves the old tree.**

## Performance

- **Duration:** about 11 min
- **Started:** 2027-01-01T15:31:39Z
- **Completed:** 2027-01-01T15:43:00Z
- **Tasks:** 2
- **Files:** 6 created
- **Draft PR:** https://github.com/o2alexanderfedin/slicevcs/pull/105 (to `develop`, stacked on #103)

## Accomplishments

- `Rust tests` and `Contract on Linux` run on the draft PR and pass.
- The first contract script mounts a writable projection with FUSE and saves 19 RESULT lines.
- The trigger and cancellation rules were checked on real runs.

## Observed behavior (case a, trigger 1)

After `new A B` in the projected workspace:

- The command exits 255 with `Internal error: Failed to check out commit ...`, caused by `unresolved root: projection supports resolved trees only`.
- The operation is already published and `@` has a conflict.
- `projection.json` still names the old operation and tree.
- `status` exits 1 and says that the working copy is stale.
- `project-read` and the FUSE mount still show the old content (`base`).

## Task Commits

1. **Task 1: end-to-end conflict run** - `68eda14` (feat), `5ca46fe` (test)
2. **Task 2: save results and check triggers** - `4786b33` (docs), `f089ba0` (docs)

## Hosted Runs

| Commit | Rust tests | Contract on Linux |
| --- | --- | --- |
| `68eda14` | [53159307740](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53159307740) passed, 2 min 6 s | [53159307794](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53159307794) failed at the comparison (expected), 2 min 16 s |
| `5ca46fe` | [53159666634](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53159666634) passed, 2 min 27 s | [53159666509](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53159666509) passed, 1 min 58 s |
| `4786b33` | [53160075355](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53160075355) cancelled | [53160075419](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53160075419) cancelled |
| `f089ba0` | [53160097258](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53160097258) passed, 2 min 12 s | [53160097183](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53160097183) passed, 2 min 12 s |

The Rust tests reported 18 and 40 passed, 0 failed.

## Decisions Made

See `key-decisions`.

## Deviations from Plan

Small additions, no change of scope:

- The script checks out the base commit in the projection before the mount. A new projection does not start there.
- The script records control readings before the trigger.
- The commit trailer follows the plan (`Claude Opus 5.6`). The executor model was Claude Sonnet 5.6.

## Issues Encountered

None.

## Not Verified

- A pull request that changes no listed path was not observed. This PR always changes listed paths.
- A change under `crates/` was not observed. Plan 04 shows it.
- A rebase from another workspace as the trigger, packed trees, and ways out of the stale state were not run.

## Next Phase Readiness

- Ready for 01-02. Wait for the runs of a push before the next push.
- CONT-01 and CONT-02 stay open in REQUIREMENTS.md, because later plans also declare them.
- This commit and the state updates are local. The next plan pushes them.

---
*Phase: 01-contract*
*Completed: 2027-01-01*

## Self-Check: PASSED

The six files, the SUMMARY and the four task commits were found.
