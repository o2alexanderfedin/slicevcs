---
phase: 02-status-and-diff
plan: 03
subsystem: cli
tags: [diff-revisions, jsonl, renames, git-comparison]

requires:
  - phase: 02-status-and-diff
    provides: "Plan 02: `renames::collect` and `renames::pair`"
provides:
  - "`diff-revisions` output format `slicevcs-metadata-diff-v2`, with one record for a rename"
  - "A hosted comparison of `diff-revisions`, `diff` and `status` with Git"
affects: [02-04 content reads, phase 2.1 metadata, phase 3 merge]

actuals:
  tokens: 9355
  tasks: 2
  commits: 3
plan_head_before: 1b3b6b5dbb1aab8550924e4898ffaaec6528afa4
plan_head_after: 84f39bd99ddd3e0fad28ba57cc8fa3c8e0fd462d

tech-stack:
  added: []
  patterns:
    - The whole result is known before the first record is printed
    - The comparison with Git uses the Git result and a written mapping, not a list of expected changes

key-files:
  created: []
  modified:
    - crates/slicevcs-cli/src/metadata_diff.rs
    - crates/slicevcs-cli/src/main.rs
    - tests/metadata_diff.sh
    - scripts/ci/native-ignore-hosted-fixtures.sh
    - docs/design/immutable-metadata-diff.md

key-decisions:
  - "`counts.changes` is the number of printed change records, so a rename counts once"
  - "`status` is compared with Git through `diff --summary`, which is compared with the templated `diff`"

requirements-completed: [DIFF-01, DIFF-02, DIFF-04]

coverage:
  - id: D1
    description: "`diff-revisions` prints one record for a rename, in the new format only"
    requirement: DIFF-01
    verification:
      - kind: unit
        ref: "metadata_diff::tests (4 tests), run 53261554520"
        status: pass
      - kind: e2e
        ref: "tests/metadata_diff.sh DIFF_FORMAT_PASS, run 53261554515"
        status: pass
    human_judgment: false
  - id: D2
    description: "`diff-revisions`, `diff` and `status` agree with Git on the listed change types, in both directions"
    requirement: DIFF-02
    verification:
      - kind: e2e
        ref: "tests/metadata_diff.sh GIT_ORACLE_PASS, 34 changes each way, run 53261554515"
        status: pass
    human_judgment: false
  - id: D3
    description: "The same two revisions give the same bytes, and a passed limit prints nothing"
    requirement: DIFF-04
    verification:
      - kind: e2e
        ref: "tests/metadata_diff.sh DIFF_FORMAT_PASS, run 53261554515"
        status: pass
    human_judgment: false
  - id: D4
    description: "The document describes the format, its fields, the rename rule and its limits"
    verification: []
    human_judgment: true
    rationale: "A person must judge if the text is clear and complete"

duration: 50min
completed: 2027-01-01
status: complete
---

# Phase 2 Plan 03: New diff format and comparison with Git Summary

**`diff-revisions` prints `slicevcs-metadata-diff-v2` with one record for a rename, and three commands agree with `git diff -M100% --no-rename-empty` on 34 changes in each direction.**

## Performance

- **Duration:** about 50 min
- **Started:** 2027-01-02T06:03:48Z
- **Completed:** 2027-01-02T06:53:28Z
- **Tasks:** 2 of 2
- **Files changed:** 5

## Accomplishments

- `metadata_diff.rs` has no tree walk of its own now. It uses `renames::collect` and `renames::pair`.
- The old format is removed. The command has no new option.
- A passed limit gives empty stdout and a failed exit code.
- The comparison with Git passed on its first hosted run. No product change was needed for it.
- `diff --summary` hides no removed path when a file becomes a folder, or the reverse. This closes an open item of Plan 02.
- The draft pull request text describes the new output: https://github.com/o2alexanderfedin/slicevcs/pull/112

## Task Commits

1. **Task 1: rename record in the new format** - `0609c9b` (feat)
2. **Task 2: comparison with Git** - `ec7b4c5` (test)
3. **Task 2: added and removed symlinks** - `84f39bd` (test)

## Record samples

Synthetic data. The header is the exact value that the hosted fixture asserts. The change record is the exact value that the test `rename_is_one_record` asserts. The complete record is copied from the log of run 53261554515. The command prints keys in alphabetical order, as in the last line.

```json
{"record":"header","format":"slicevcs-metadata-diff-v2","trusted_local_only":true}
{"record":"change","path":"new","old_path":"old","change":"renamed","before":{"kind":"file","executable":false},"after":{"kind":"file","executable":true},"content_changed":false,"executable_changed":true,"copy_metadata_changed":false}
{"counts": {"changes": 12, "entries_compared": 1038, "equal_subtrees_skipped": 1, "tree_reads": 7}, "file_payload_reads": 0, "record": "complete"}
```

## Differences from Git

No difference was accepted as an exception. The comparison uses only this mapping:

- `status` and `diff` show `M` where Git shows `T` (type change). The kinds and executable bits that `diff` prints must still agree.
- Git has no folder records, so the folder records of `diff-revisions` are left out.
- A `type_changed` record between a file and a folder is read as its file side (`A` or `D`).

Known differences outside this comparison are in `docs/design/immutable-metadata-diff.md`, "Renames".

## Hosted runs

All five workflows passed on `84f39bd`:

| Workflow | Run |
|----------|-----|
| Rust tests | 53261554520 |
| Native workspace ignore | 53261554515 |
| Contract on Linux | 53261554386 |
| Native Git mirror fixture | 53261554430 |
| GitFlow | 53261554574 |

One earlier run failed. Run 53257931175 (mirror fixture, on `0609c9b`) stopped at `tests/git_mirror_supervisor.sh` with "root re-enable failed". A second attempt on the same commit passed. The cause was not looked for. It is in `deferred-items.md`.

## Decisions Made

None beyond the plan. See `key-decisions`.

## Deviations from Plan

No bug needed a fix.

- The commit messages name Claude Sonnet 5.6, the model that did the work. The plan says Claude Opus 5.6.
- No test was seen to fail first. Builds run only on hosted runners, so the tests and the code are in one commit.
- `renames.rs` did not need a change, although the plan lists it.
- The comparison has two cases more than the plan lists: a file that becomes a folder with other bytes, and (`84f39bd`) an added and a removed symlink. The second was added because DIFF-02 names added and removed symlinks.
- Task 2 also changed the document (two sentences in "Checks").
- The failed mirror job was run again on the same commit.
- The pull request text was updated.

## Issues Encountered

Only the mirror run above.

## Known Stubs

None.

## Not proved

- The comparison with Git ran on a plain standalone store only, not on packed or pooled stores.
- The comparison has no merge, conflicted commit, Gitlink or set of more than 100 equal files.
- Through the real command, only the limit check after pairing ran. The walk limit ran in a unit test of `diff`. The depth and tree-read limits ran only in the unit test of `collect`.
- `diff-revisions --help` was not run. That there is no new option was read in the source.
- `file_payload_reads` is still the constant 0. Plan 02-04 measures it.
- Memory and time at a large number of changes are not measured.

## User Setup Required

None.

## Next Phase Readiness

Plan 02-04 can measure content reads. The final docs commit of this plan is local and goes out with the next push.

---
*Phase: 02-status-and-diff*
*Completed: 2027-01-01*

## Self-Check: PASSED

The three task commits are ancestors of HEAD and the changed files exist.
