---
phase: 02-status-and-diff
plan: 01
subsystem: cli
tags: [jujutsu-patch, writable-projection, status, diff, fuse]

requires:
  - phase: 01-contract
    provides: Contract scripts and saved Linux results for interrupted and conflicted projections
provides:
  - "`status`, `st` and `diff` show staged edits of a writable projection and leave them staged"
  - Jujutsu patch with a staged view and new pins
  - Fixture checks for the staged view, the refusals and concurrent writes
affects: [02-02 renames in staged edits, 02-04 pull request]

actuals:
  tokens: 10861
  tasks: 3
  commits: 3
plan_head_before: 791e5d0f1997bbb04b0b797ce0335477a92ff457
plan_head_after: f0ff023a84dd55e86189e5fb24a86c88d68f3673

tech-stack:
  added: []
  patterns:
    - A read command takes the working-copy lock, reads the staged tree and drops the lock without finish()
    - The fixture compares hashes of all saved state before and after a read command

key-files:
  created:
    - .planning/phases/02-status-and-diff/deferred-items.md
  modified:
    - patches/jj-native-ignore.patch
    - crates/slicevcs-cli/src/projection.rs
    - tests/writable_projection.sh
    - tests/contract_interrupted_rebase.sh
    - scripts/ci/native-ignore-hosted-fixtures.sh
    - scripts/bootstrap.sh
    - docs/build.md
    - .github/workflows/native-ignore.yml
    - .github/workflows/release-qualification.yml
    - docs/design/writable-projection-staging.md
    - docs/design/storage-and-vcs-contract.md

key-decisions:
  - "The type of working copy decides the staged view, not what is staged at that time"
  - "diff -r asks for copy records only if the commit pairs match the trees that it shows"

requirements-completed: [DIFF-03]

coverage:
  - id: D1
    description: "`status` in a writable projection shows staged edits and writes nothing"
    requirement: DIFF-03
    verification:
      - kind: e2e
        ref: "tests/writable_projection.sh STAGED_STATUS_PASS packed=0 and 1, run 53250355157"
        status: pass
    human_judgment: false
  - id: D2
    description: "Each `diff` form shows staged content where it names `@` and writes nothing"
    requirement: DIFF-03
    verification:
      - kind: e2e
        ref: "tests/writable_projection.sh STAGED_DIFF_PASS packed=0 and 1, run 53250355157"
        status: pass
    human_judgment: false
  - id: D3
    description: "Unclear states are refused without a change, and `status` during `project-write` shows no partial state"
    requirement: DIFF-03
    verification:
      - kind: e2e
        ref: "tests/writable_projection.sh STAGED_REFUSAL_PASS packed=0 and 1, run 53250355157"
        status: pass
    human_judgment: false
  - id: D4
    description: "The hint and the two refusal messages tell a user what happened and what to do"
    verification: []
    human_judgment: true
    rationale: "Only a person can say if the messages are clear (plan 02-01, Task 3)"

duration: 38min
completed: 2027-01-01
status: complete
---

# Phase 2 Plan 01: Staged edits in status and diff Summary

**In a writable projection, `status` and `diff` show the staged edits and leave them staged, with no operation, commit, tree or index written.**

## Performance

- **Duration:** 38 min to the end of the verification
- **Started:** 2027-01-02T04:22:42Z
- **Completed:** 2027-01-02T05:01:35Z
- **Tasks:** 3 of 3
- **Files changed:** 11 in the three task commits

## Accomplishments

- The patch adds a staged view to Jujutsu. It starts no transaction and does not call `finish()`.
- Each `diff` form that names `@` uses the staged tree.
- Several operation heads, a stale workspace and an unexpected control file are refused. Nothing changes.
- Draft pull request: https://github.com/o2alexanderfedin/slicevcs/pull/112

## Task Commits

1. **Task 1: staged `status`** - `8077b75` (feat)
2. **Task 2: every `diff` form** - `48f8090` (feat)
3. **Task 3: refusals, concurrent writes, documents** - `f0ff023` (test)

New pins: `jj_patch_tree` is `54e66329a697f4289cbe6f7c12e477ca9da7d559` and `jj_pin` is `e43d9bb7724924d43be726e4f1d673f5f692e4cc`.

## Hosted runs

All workflows passed on each of the three pushes. No push failed. Runs of the last push (`f0ff023`):

| Workflow | Run |
|----------|-----|
| Native workspace ignore | 53250355157 |
| Contract on Linux | 53250355192 |
| Rust tests | 53250355209 |
| Native Git mirror fixture | 53250355137 |
| GitFlow | 53250355202 |

`tests/contract_expected.txt`, `Cargo.toml` and `Cargo.lock` did not change.

## Decisions Made

None beyond the plan. See `key-decisions`.

## Deviations from Plan

No bug needed a fix.

- The commit messages name Claude Sonnet 5.6, the model that did the work. The plan says Claude Opus 5.6.
- The fixture has two checks that the task text does not list: `diff --tool`, and `-r` on a child of `@`. Both come from the RESEARCH table of `diff` forms.
- The pull request text changed again after Task 3, so that it tells what is done.

## Issues Encountered

None. See [deferred-items.md](deferred-items.md) for two items that this plan did not change.

## Known Stubs

- `WorkingCopy::tree_copy_records` in `patches/jj-native-ignore.patch` returns no records. Thus a staged rename shows as a removal and an add. Plan 02-02 gives it content, as planned.

## Not proved

- `diff` forms that read file content, during `project-write`. Only `status` was tested.
- Pooled stores: the integration test runs `status` with staged edits, but no test checks its output or `diff`.
- The second read of the operation heads under the lock, for a command between its two writes. No test makes that state on purpose.
- The rule for copy records in `diff -r` has no effect until Plan 02-02. No test checks it.
- `release-qualification.yml` does not run on this pull request. Its new pins have a local check only.
- A person did not yet read the messages (D4).

## Messages for the human check

From run 53250355157:

```text
Hint: The projection has staged edits that are not in `@` yet. The next command that saves the workspace, such as `slicevcs commit`, records them.
```

```text
Error: Cannot show staged edits: the repository has several operation heads
Hint: Run `slicevcs log --ignore-working-copy` once. It joins the operation heads and keeps the staged edits.
```

```text
Error: Cannot show staged edits for several heads that include `@`
Hint: Use `-r @`, or use `--from` and `--to`.
```

## User Setup Required

None.

## Next Phase Readiness

Plan 02-02 can return copy records from `tree_copy_records`. The two commands already use them for the staged tree.

---
*Phase: 02-status-and-diff*
*Completed: 2027-01-01*

## Self-Check: PASSED

The three task commits are ancestors of HEAD and the created files exist.
