---
phase: 01-contract
plan: 02
subsystem: projection
tags: [fuse, conflict-markers, jujutsu, prototype]

requires:
  - phase: 01-contract plan 01
    provides: Hosted Rust tests, hosted contract runs on real FUSE, tests/lib/contract.sh
provides:
  - "Verdict: conflict markers are practical for a fixed read-only mount (mount-revision)"
  - A list of what Phase 3 must still prove, and three design notes
affects: [phase-3-merge, MERG-06, MERG-07]

estimate:
  tokens: 70000
actuals:
  tokens: 5975
  tasks: 2
  commits: 1
commits: 1
plan_head_before: 2fd323b68e773aa317b8785764f43125cdf404e6
plan_head_after: a35e79771371f14bd0b1404fd98f9900bb049654

tech-stack:
  added: []
  patterns: []

key-files:
  created: []
  modified:
    - docs/design/contract-linux-results.md

key-decisions:
  - "Conflict markers are practical for a fixed read-only mount; writable mounts and projected workspaces are not yet proven"
  - "The marker style of a projected workspace stays open for the Phase 3 discussion"

patterns-established: []

requirements-completed: [CONT-01]

coverage:
  - id: D1
    description: "A mounted conflicted commit passes the three criteria on real FUSE"
    requirement: "CONT-01"
    verification:
      - kind: e2e
        ref: "tests/contract_marker_prototype.sh on experiment/conflict-markers, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53161787337"
        status: pass
    human_judgment: false
  - id: D2
    description: "Edited marker text parses back to one resolved file; unedited text stays a conflict"
    requirement: "CONT-01"
    verification:
      - kind: unit
        ref: "projection::tests::prototype_markers_parse_back, https://github.com/o2alexanderfedin/slicevcs/actions/runs/53161787331"
        status: pass
    human_judgment: false
  - id: D3
    description: "The results file gives the verdict, its limits and the open points for Phase 3"
    requirement: "CONT-01"
    verification: []
    human_judgment: true
    rationale: "The text must be compared with the run log by reading."
  - id: D4
    description: "No prototype code is in the product branch"
    verification:
      - kind: other
        ref: "git diff --quiet origin/develop...feature/6-contract -- crates (exit 0); PR 106 closed without a merge"
        status: pass
    human_judgment: false

duration: 8min
completed: 2027-01-01
status: complete
---

# Phase 1 Plan 02: Conflict marker prototype Summary

**Conflict markers are practical for a fixed read-only mount: on real FUSE the mounted bytes of two conflicted files equal what the on-disk workspace wrote.**

## Performance

- **Duration:** about 8 min
- **Started:** 2027-01-01T15:50:00Z (approximate)
- **Completed:** 2027-01-01T15:58:00Z
- **Tasks:** 2
- **Files:** 1 modified on the feature branch; 4 on the experiment branch

## Verdict

`Conflict markers practical: yes`, for `mount-revision` only.

| Criterion | Evidence | Result |
| --- | --- | --- |
| 1. Size and partial read | 189 and 189 bytes; 205,072 and 205,072 bytes; partial reads at 5 and 150,000 match | pass |
| 2. Same bytes as on disk | `cmp` exit 0 for the two conflicted files and the clean file | pass |
| 3. `cat`, `grep`, `sha256sum` | Exit 0 for all three files | pass |
| Parse-back (not part of the verdict) | `prototype_markers_parse_back ... ok` | pass |

## Task Commits

1. **Task 1: prototype and run** - `c060d7ae843d8faa1115725934aa507bab44336d` (experiment), only on `experiment/conflict-markers`
2. **Task 2: record the verdict** - `a35e797` (docs), pushed to `feature/6-contract`

## Hosted Runs

| Commit | Workflow | Result |
| --- | --- | --- |
| `c060d7a` | [Contract on Linux](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53161787337) | passed |
| `c060d7a` | [Rust tests](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53161787331) | passed |
| `c060d7a` | [Native Git mirror fixture](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53161787320) | passed |
| `a35e797` | [Contract on Linux](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53162241887) | passed |
| `a35e797` | [Rust tests](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53162241865) | passed |

Experiment PR: https://github.com/o2alexanderfedin/slicevcs/pull/106, closed without a merge. The remote branch is kept.

## Notes for Phase 3

The results file has the three design notes. Also seen in the prototype code and the run:

- The marker labels in the file contain change IDs, commit IDs and descriptions, so the bytes and the size depend on them.
- The prototype walks the whole tree for each folder listing. The product should not copy that.
- A conflicted folder has different tree IDs on each side, so the lookup of a folder needs its own case, besides the case of a file.

## Decisions Made

See `key-decisions`.

## Deviations from Plan

- The pinned Jujutsu source was read from an existing read-only copy (HEAD equal to `jj_pin`) instead of a new fetch. The copy was not deleted, as the orchestrator asked.
- The commit trailer is `Claude Opus 5.6`, as the plan and the orchestrator say. The executor model was Claude Sonnet 5.6.
- The push of `feature/6-contract` also carried the local commit `2fd323b` of plan 01-01, as that plan expected.

No auto-fixes: the first push built, and all checks passed on the first run.

## Issues Encountered

None.

## Not Verified

- Writable mounts, projected workspaces and staged edits of files with markers.
- Other marker styles, more than two sides, binary files, executable files, CRLF line ends.
- Conflicts that are not between files. The prototype refuses them.

## Next Phase Readiness

- Ready for 01-03. The verdict is yes, so MERG-06 and MERG-07 need no user decision.
- CONT-01 stays open in REQUIREMENTS.md, because the other risky cases are not run yet.
- The SUMMARY and state commit is local. The next plan pushes it.

## Self-Check: PASSED

The results file, commit `a35e797` and the experiment commit `c060d7a` were found.
