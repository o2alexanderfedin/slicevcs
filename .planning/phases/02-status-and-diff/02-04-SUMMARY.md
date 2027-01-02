---
phase: 02-status-and-diff
plan: 04
subsystem: cli
tags: [content-reads, path-history, diff-revisions, log, measurement]

requires:
  - phase: 02-status-and-diff
    provides: "Plan 03: `diff-revisions` format v2 and the draft pull request"
provides:
  - "A counter of content reads in the real command, printed as `file_payload_reads`"
  - "A hosted measurement with equal, very wide and very deep trees, and a positive control"
  - "A hosted test of the commits that `log PATH` lists"
affects: [phase 2.1 metadata, phase 3 merge]

actuals:
  tokens: 5425
  tasks: 3
  commits: 5
plan_head_before: 4d3c809b9fc196853a7b582813c5711d7fffca18
plan_head_after: 00cffe1731887cfb854e6a0e60b430364584c9db

tech-stack:
  added: []
  patterns:
    - A zero is accepted only with a control that is not zero, and with proof that the command did its work
    - A fixture collects its failures and prints every observed result before it fails

key-files:
  created:
    - tests/diff_reads.sh
    - tests/path_history.sh
  modified:
    - crates/slicevcs-cli/src/backend.rs
    - crates/slicevcs-cli/src/metadata_diff.rs
    - crates/slicevcs-cli/src/main.rs
    - scripts/ci/native-ignore-hosted-fixtures.sh
    - docs/design/immutable-metadata-diff.md
    - docs/design/storage-and-vcs-contract.md

key-decisions:
  - "A content read is one call of `SliceBackend::read_file` that opens content; `SLICEVCS_REPORT_CONTENT_READS=1` prints the count as a test aid"
  - "Path history needs no new command: `log PATH` and `files()` already give the commits that changed a path"

requirements-completed: [DIFF-05, DIFF-06]

coverage:
  - id: D1
    description: "Equal, wide and deep trees cost no content read, and `diff --git` of one changed file costs 2"
    requirement: DIFF-06
    verification:
      - kind: e2e
        ref: "tests/diff_reads.sh DIFF_READS_PASS wide=10000 deep=200, run 53268188534"
        status: pass
    human_judgment: false
  - id: D2
    description: "`log PATH` and `files()` list the commits that changed a path, and do not follow renames"
    requirement: DIFF-05
    verification:
      - kind: e2e
        ref: "tests/path_history.sh PATH_HISTORY_PASS packed=0 and 1, run 53268188534"
        status: pass
    human_judgment: false
  - id: D3
    description: "The documents and the pull request text tell what was measured, what changes for a user and what scripts must change"
    verification: []
    human_judgment: true
    rationale: "A person must judge if the text is clear and complete"

duration: 55min
completed: 2027-01-01
status: complete
---

# Phase 2 Plan 04: Measured content reads and path history Summary

**With 10000 files in one folder and a chain of 200 folders, the diff commands open no file content, a control opens 2, and `log PATH` lists the commits that changed a path.**

## Performance

- **Duration:** about 55 min, most of it waiting for hosted runs
- **Started:** 2027-01-02T07:02:18Z
- **Completed:** 2027-01-02T07:57:40Z
- **Tasks:** 3 of 3
- **Files changed:** 8 in the five product commits

## Accomplishments

- `file_payload_reads` is a counted number now. It was a constant 0.
- Path history already worked. A test shows it now; no product code changed for it.
- The draft pull request tells what changes for a user and for scripts: https://github.com/o2alexanderfedin/slicevcs/pull/112

## Task Commits

1. **Task 1: count content reads** - `364b63a` (feat)
2. **Task 1: fix of the read fixture** - `884590c` (fix)
3. **Task 2: path history test** - `a6047f9` (test)
4. **Task 3: documents** - `6dbe1cb` (docs)
5. **Task 3: one sentence corrected** - `00cffe1` (docs)

## Measured content reads

Copied from the log of run 53268188534, on `00cffe1`:

```text
DIFF_READS case=equal-revision wide=10000 deep=200 tree_reads=0 content_reads=0 ms=35
DIFF_READS case=equal-trees wide=10000 deep=200 tree_reads=0 content_reads=0 ms=22
DIFF_READS case=change-elsewhere wide=10000 deep=200 tree_reads=2 content_reads=0 ms=12
DIFF_READS case=change-inside wide=10000 deep=200 tree_reads=404 content_reads=0 ms=29
DIFF_READS case=status-clean wide=10000 deep=200 tree_reads=- content_reads=0 ms=34
DIFF_READS case=diff-equal-trees wide=10000 deep=200 tree_reads=- content_reads=0 ms=35
DIFF_READS case=status-rename wide=10000 deep=200 tree_reads=- content_reads=0 ms=51
DIFF_READS case=summary-rename wide=10000 deep=200 tree_reads=- content_reads=0 ms=33
DIFF_READS case=control wide=10000 deep=200 tree_reads=- content_reads=2 ms=39
DIFF_READS_PASS wide=10000 deep=200
```

The document names run 53266275974, on `a6047f9`, as the plan says. Its counts are the same. The product code did not change between the two commits.

The sizes are the defaults. The whole fixture takes about 2 seconds, so `WIDE_FILES` was not lowered. The sizes were not raised.

## Path history

All cases gave the result that 02-RESEARCH.md Q5 describes, for plain and packed trees (run 53268188534). Each was checked with `log PATH` and with `log -r 'files("PATH")'`. The lists are newest first.

| Case | Observed list |
|------|---------------|
| Edited text file | edit text, add all |
| Edited binary file | edit binary, add all |
| Executable bit | change mode, add all |
| Removed file | remove gone, add all |
| Folder | remove dir a, edit nested file, add dir c, edit dir a, add all |
| Old name of a rename | rename, edit old, add old |
| New name of a rename | edit new, rename |
| Merge that only joins | left, base |
| Merge with its own change | merge with own change, left, base |
| Rebase into a conflict | ours, theirs, base |

`log --summary new.txt` shows the rename commit as `R {old.txt => new.txt}`. Commits that changed only other files, and an empty commit, are in no list.

## Hosted runs

| Commit | Native workspace ignore | Rust tests | Contract on Linux | Mirror fixture | GitFlow |
|--------|-------------------------|------------|-------------------|----------------|---------|
| `364b63a` | 53263718220, **failed** | 53263718227 | 53263718231 | 53263718347 | 53263718242 |
| `884590c` | 53265171827 | 53265171826 | 53265171803 | 53265171841 | 53265171807 |
| `a6047f9` | 53266275974 | 53266275977 | 53266275911 | 53266276014 | 53266276123 |
| `6dbe1cb` | 53267270724 | 53267270708 | 53267270781 | 53267270741 | 53267270742 |
| `00cffe1` | 53268188534 | 53268188487 | 53268188458 | 53268188548 | 53268188473 |

All runs without a mark passed. The text edit of the pull request started one more GitFlow run (53267301371), which passed.

One run failed. In run 53263718220 the new read fixture stopped at `mkdir`, before it ran a command: `cannot create directory ... No such file or directory`. The script did not make the parent folders. `884590c` fixed it. No job was run again.

The pin check passed on this machine (`DERIVED_PINS_OK`; 8 and 7 places; no old ID). `tests/contract_expected.txt`, `Cargo.toml` and `Cargo.lock` have no change against `develop`.

## Decisions Made

None beyond the plan. See `key-decisions`.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Bug] The read fixture did not make the parent folders of the deep chain**
- **Found during:** Task 1
- **Fix:** `mkdir -p`
- **Files modified:** `tests/diff_reads.sh`
- **Commit:** `884590c`

### Other differences

- The commit messages name Claude Sonnet 5.6, the model that did the work. The plan says Claude Opus 5.6.
- One more commit (`00cffe1`). The document said that saving by `log` was not tested. `tests/contract_interrupted_rebase.sh` tests it with `log -r @`.
- The read fixture checks more than the task lists: the output is the same without the variable, and a failed command also prints the report line.
- No expected value from the plan or the research was wrong.
- `state.advance-plan` wrote "Phase complete" in STATE.md. It is changed by hand to "All plans executed", because the phase is not complete.

## Issues Encountered

Only the failed run above.

## Known Stubs

None.

## Not proved

- The counter counts how often the backend opens file content. It does not count bytes, disk reads or cache reads. It says nothing about speed or memory.
- The measurement ran on a plain standalone store only, not on packed or pooled stores.
- `status` and `diff` with staged edits in a writable projection were not measured.
- Tree reads of `status` and `diff` are not measured.
- The move in the measurement is one file in the root. No move inside the wide folder or the deep chain was measured.
- That no report line shows without the variable was checked for `diff --git`, `diff-revisions` and `status`, not for every command.
- `log PATH` was not tested with a conflicted parent, a merge that is conflicted only by the automatic join, a symlink, a file that became a folder, several paths, or in a writable projection. The document says from the code that a conflicted parent can cost content reads.
- In the rebase case, `ours` changed `f` before the rebase, so it is in the list with or without the conflict. The case shows that the conflicted commit is listed, not that the conflict is the reason.
- `release-qualification.yml` does not run on this pull request. Its pins have the local check only.
- A person did not yet read the documents, the pull request text, or the messages of Plan 01.

## User Setup Required

None.

## Next Phase Readiness

The four plans of the phase are done. Code review, validation, security and verification come next. The pull request stays a draft. The summary commit is local and goes out with the next push.

---
*Phase: 02-status-and-diff*
*Completed: 2027-01-01*

## Self-Check: PASSED

The five product commits are ancestors of HEAD and the created files exist.
