---
phase: 02-status-and-diff
verified: 2027-01-02T08:33:50Z
status: human_needed
score: 38/41 must-haves verified
covered_files:
  - ".github/workflows/native-ignore.yml"
  - ".github/workflows/release-qualification.yml"
  - ".planning/phases/02-status-and-diff/02-01-PLAN.md"
  - ".planning/phases/02-status-and-diff/02-01-SUMMARY.md"
  - ".planning/phases/02-status-and-diff/02-02-PLAN.md"
  - ".planning/phases/02-status-and-diff/02-02-SUMMARY.md"
  - ".planning/phases/02-status-and-diff/02-03-PLAN.md"
  - ".planning/phases/02-status-and-diff/02-03-SUMMARY.md"
  - ".planning/phases/02-status-and-diff/02-04-PLAN.md"
  - ".planning/phases/02-status-and-diff/02-04-SUMMARY.md"
  - "crates/slicevcs-cli/src/backend.rs"
  - "crates/slicevcs-cli/src/main.rs"
  - "crates/slicevcs-cli/src/metadata_diff.rs"
  - "crates/slicevcs-cli/src/projection.rs"
  - "crates/slicevcs-cli/src/renames.rs"
  - "docs/build.md"
  - "docs/design/immutable-metadata-diff.md"
  - "docs/design/storage-and-vcs-contract.md"
  - "docs/design/writable-projection-staging.md"
  - "patches/jj-native-ignore.patch"
  - "scripts/bootstrap.sh"
  - "scripts/ci/native-ignore-hosted-fixtures.sh"
  - "tests/contract_interrupted_rebase.sh"
  - "tests/diff_reads.sh"
  - "tests/metadata_diff.sh"
  - "tests/path_history.sh"
  - "tests/renames.sh"
  - "tests/writable_projection.sh"
covered_digest: "v4:sha256:5ddebb6839d03389ee76db23f62586f2e76805e77e0ac6871b41dd966214d9b3"
behavior_unverified: 0
overrides_applied: 0
decision_coverage:
  honored: 0
  total: 0
  not_honored: []
human_verification:
  - test: "Decide if `M` in `status` is enough for a type change and for an executable-bit change (success criterion 1, DIFF-02)"
    expected: "Accept, or require `status` to name the kind of change"
    why_human: "`status` shows that the file changed, but not which of the three kinds of change it is"
  - test: "Decide if reads that build the joined parent tree of a merge are allowed (success criterion 4, DIFF-06)"
    expected: "Accept, or require that a clean `status` on a merge reads no content"
    why_human: "A clean `status` on such a merge shows no change and reads content 9 times"
  - test: "Decide on the plan 01 truth that `status` and `diff` write no tree or index"
    expected: "Accept the narrower rule in the document (no operation, no commit, `projection.json` unchanged), or require a change"
    why_human: "The document says that a joined tree or a missing index can be saved. No run shows either case"
  - test: "Read the messages of `status` with staged edits, with several operation heads, with a refused `diff -r` and in a stale workspace"
    expected: "Each message says what happened and what to do next, without knowledge of the code"
    why_human: "Only a person can say if the messages are clear. The stale message names `jj`, not `slicevcs`"
  - test: "Confirm plan 01: `tests/contract_expected.txt` was not changed to get a green run"
    expected: "Holds"
    why_human: "Judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Confirm plan 02: rename or copy data is not saved"
    expected: "Holds"
    why_human: "Judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Confirm plan 03: the comparison with Git was not made to pass by changing Git's result by hand"
    expected: "Holds"
    why_human: "Judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Confirm plan 04: the documents claim no speed, time comparison or physical reads from the read counts"
    expected: "Holds"
    why_human: "Judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Confirm plan 04: no measured number is written without its commit and run"
    expected: "Holds"
    why_human: "Judgment-tier prohibition (unverified-prohibition, human review recommended)"
---

# Phase 2: Status and diff Verification Report

**Phase Goal:** A user can see exactly what changed, between revisions and in staged work, including renames
**Verified:** 2027-01-02T08:33:50Z
**Status:** human_needed
**Re-verification:** No, first verification

## Goal Achievement

No failed item and no missing or stub code was found. Nine items need a decision by a person.

The product code and tests are judged at f580f2c. Later commits change only `ROADMAP.md` and `02-SECURITY.md`. The build log of run 53270579298 shows `source_commit=f580f2c09cdc79d5e68c52f1e5af24d618d611f3` and `jj_tree=b2497edbd90d729a3182c9e4c288c99e2d118210`.

| Hosted run on f580f2c | Name | Result |
|-----|------|--------|
| 53270579365 | GitFlow | success, `GitFlow route accepted` |
| 53270579336 | Rust tests | success |
| 53270579304 | Contract on Linux | success, six `CONTRACT_PASS` |
| 53270579332 | Native Git mirror fixture | success |
| 53270579298 | Native workspace ignore | success, `Failed: none` |

**Which run executes `diff_reads.sh`:** not 53270579304. No step of that run names it. Run 53270579298 executes it, in job `native-ignore`, through `check diff-reads` (`scripts/ci/native-ignore-hosted-fixtures.sh:104`). The same job runs `metadata_diff.sh`, `renames.sh`, `writable_projection.sh` and `path_history.sh`.

### Success Criteria

| # | Criterion | Status | Code and test | Run |
|---|-----------|--------|---------------|-----|
| SC1 | All change types and renames in `status`, `diff` and `diff-revisions`, equal to an independent result (DIFF-01, DIFF-02) | NEEDS HUMAN, only for the `M` letter | `renames.rs:52,141`; `backend.rs:226,361`; `metadata_diff.rs:96`; `metadata_diff.sh:306-315` | 53270579298 |
| SC2 | Staged changes can be compared and stay the same (DIFF-03) | VERIFIED | `projection.rs:299,325`; patch `workspace_helper_keeping_staged`; `writable_projection.sh:138-362` | 53270579298 |
| SC3 | Same versioned output every time; commits of a path, renames not followed (DIFF-04, DIFF-05) | VERIFIED | `metadata_diff.sh:55-58`; `path_history.sh` | 53270579298, 53270579336 |
| SC4 | Measured proof of no content reads for equal trees, very wide and very deep (DIFF-06) | NEEDS HUMAN, only for merges | `backend.rs:308,327`; `diff_reads.sh:96-116` | 53270579298 |

### Plan Truths

| Plan | Truth (short) | Status | Evidence in run 53270579298 unless named |
|------|---------------|--------|----------|
| 01 | Staged adds, edits and removals show and stay staged | VERIFIED | `STAGED_STATUS_PASS`, `STAGED_DIFF_PASS`, packed 0 and 1 |
| 01 | No operation, commit, tree or index is written; `projection.json` keeps its bytes | UNCERTAIN | Operation, commit and `projection.json`: proven. Tree and index: see below |
| 01 | Hint, also for an empty list | VERIFIED | `STAGED_STATUS_PASS` |
| 01 | Ordinary `diff` still warns | VERIFIED | `writable_projection.sh:202-212` |
| 01 | Every `diff` form with `@` uses staged content; several heads refused; `-r @-` committed | VERIFIED | `STAGED_DIFF_PASS` |
| 01 | Several operation heads: refused, heads unchanged | VERIFIED | `STAGED_REFUSAL_PASS` |
| 01 | Stale projection: refused, staged edits stay | VERIFIED | `STAGED_REFUSAL_PASS` |
| 01 | `status` during `project-write` shows before or after | VERIFIED | `status 1 saw 1 of the new files` up to `status 5 saw 9`, then 10 |
| 01 | Other commands still save; ordinary `status` still snapshots | VERIFIED | `commit` step, `RENAMES_PASS` |
| 02 | A move without content change is one rename in `status`, `diff`, `log`, `show` | VERIFIED | `RENAMES_PASS`, packed 0 and 1 |
| 02 | Pairs follow Git: path order, same file name first | VERIFIED | `follows_git_order ... ok` (53270579336); `GIT_ORACLE_PASS` |
| 02 | Removed `p/name`, added `a/other` and `z/name`: `a/other` is the rename | VERIFIED | `follows_git_order ... ok`; `RENAMES_PASS` |
| 02 | Empty files, symlink against file, executable bit | VERIFIED | `empty_files_never_pair`, `kinds_and_modes` |
| 02 | More than 100 equal files | VERIFIED | `more_than_100_candidates` |
| 02 | File to folder and back | VERIFIED | `file_and_folder_swap`; `GIT_ORACLE_PASS` |
| 02 | A merge shows every removed path | VERIFIED | `MERGE_RENAMES_PASS` |
| 02 | `diff -r` with several heads or unrelated parents hides nothing | VERIFIED | `MERGE_RENAMES_PASS` |
| 02 | Conflicted commit or passed limit shows add and removal | VERIFIED | Conflict: `MERGE_RENAMES_PASS`. Limit: read in `backend.rs` only, no command test |
| 02 | A staged rename shows and stays staged | VERIFIED | `STAGED_RENAME_PASS` |
| 03 | Only v2, no old option | VERIFIED | `metadata_diff.rs`, `main.rs`; `DIFF_FORMAT_PASS` |
| 03 | A rename is one record with the executable bit | VERIFIED | `rename_is_one_record ... ok` |
| 03 | Same bytes twice, nothing changed | VERIFIED | `metadata_diff.sh:55-58` and the state comparison |
| 03 | Path order | VERIFIED | `records_are_in_path_order ... ok` |
| 03 | Passed limit prints nothing | VERIFIED | `passed_limit_prints_nothing ... ok` |
| 03 | A limit equal to the count passes | VERIFIED | Same test |
| 03 | File to folder: rename and folder record | VERIFIED | `folder_side_has_its_own_record ... ok` |
| 03 | The three commands agree with Git in both directions | VERIFIED | `compared 34 changes with Git, ab` and `ba` |
| 03 | `status` and `--summary` show `M`; `diff` and `diff-revisions` show which | VERIFIED | `GIT_ORACLE_PASS`. See SC1 |
| 04 | The count comes from a counter | VERIFIED | `backend.rs:308,327`; `metadata_diff.rs:110` |
| 04 | Positive control reads more than 0 | VERIFIED | `case=control ... content_reads=2` |
| 04 | Equal revisions cost 0 | VERIFIED | Lines below |
| 04 | Wide and deep folders skipped, 0 reads | VERIFIED | `case=change-elsewhere` |
| 04 | Changes inside them found with 0 reads | VERIFIED | `case=change-inside` |
| 04 | Renames cost 0 | VERIFIED | `case=status-rename`, `case=summary-rename` |
| 04 | Without the variable, output is unchanged | VERIFIED | `diff_reads.sh` compares the output; `DIFF_READS_PASS` |
| 04 | `log PATH` lists the right commits | VERIFIED | `PATH_HISTORY_PASS packed=0` and `1` |
| 04 | History does not follow renames | VERIFIED | `log old.txt -> rename\|edit old\|add old`; `log new.txt -> edit new\|rename` |

**Score:** 38/41 verified (4 criteria and 37 plan truths). SC1 and SC4 wait for a person. One plan truth is uncertain.

### The Uncertain Truth

`writable-projection-staging.md:47-49` says that `status` and `diff` write no operation and no commit, but "can save a joined tree of several commits or a missing index". The review (IN-02) found this and only the document was changed. The test makes the index first, and leaves new content chunks out of the comparison.

It is not marked failed because the two cases were read in code and text and no run shows them, and the roadmap criterion (staged changes unchanged) is proven. If the wording of the plan must hold exactly, it is a gap. To accept the deviation:

```yaml
overrides:
  - must_have: "status, st and each diff form write no operation, commit, tree or index, and projection.json keeps the same bytes"
    reason: "Read commands may save a joined tree or a missing index; history and staged edits are unchanged"
    accepted_by: "{name}"
    accepted_at: "{ISO timestamp}"
```

### `M` for Type and Executable Changes

Success criterion 1 says that a user sees type and executable-bit changes in `status`. `status` shows `M`, as Jujutsu does. The research file records this as accepted on 2027-01-01, but the context file does not list it as a user decision. To accept it:

```yaml
overrides:
  - must_have: "A user sees added, removed, modified, type and executable-bit changes in status, diff and diff-revisions"
    reason: "status keeps the Jujutsu letter M; diff and diff-revisions show the kind"
    accepted_by: "{name}"
    accepted_at: "{ISO timestamp}"
```

### Content Reads on a Merge

Success criterion 4 says that diff reads no file content when tree identity is equal. A clean `status` on a merge whose parents changed the same file reads content to build the joined parent tree, and then finds no change. The document says this. Comparisons of two stored trees that are equal read nothing. To accept it:

```yaml
overrides:
  - must_have: "A maintainer can see measured proof that diff reads no file content when tree identity is equal, including very wide and very deep folders"
    reason: "Building the joined parent tree of a merge is not part of the comparison"
    accepted_by: "{name}"
    accepted_at: "{ISO timestamp}"
```

## Log Evidence

### Content reads (`tests/diff_reads.sh`, run 53270579298)

| Case | Command | Tree reads | Content reads |
|------|---------|-----------:|--------------:|
| equal-revision | `diff-revisions A A` | 0 | 0 |
| equal-trees | `diff-revisions B C` | 0 | 0 |
| change-elsewhere | `diff-revisions A B` | 2 | 0 |
| change-inside | `diff-revisions B D` | 404 | 0 |
| status-clean | `status` | - | 0 |
| diff-equal-trees | `diff --from B --to C` | - | 0 |
| status-rename | `status` | - | 0 |
| summary-rename | `diff --summary` | - | 0 |
| control | `diff --git --from A --to B` | - | 2 |
| merge-control | `status` on a merge | - | 9 |
| link-control | `diff --git`, changed symlink on that merge | - | 5 |

All with `wide=10000 deep=200`. The lines of the two new cases (`...` marks left-out lines):

```
...
slicevcs: content_reads=9
The working copy has no changes.
...
DIFF_READS case=merge-control wide=10000 deep=200 tree_reads=- content_reads=9 ms=24
slicevcs: content_reads=5
diff --git a/link b/link
...
-target-a
...
+target-b
...
DIFF_READS case=link-control wide=10000 deep=200 tree_reads=- content_reads=5 ms=23
...
DIFF_READS_PASS wide=10000 deep=200
```

**`link-control` does not prove its point.** This is read from the script and the counts, not from a run. The case reports 5 reads, but one changed symlink has only 2 targets. It runs on the same merge as `merge-control`, which reads content with no symlink change. Its check is only "more than 0", so it would also pass if symlink targets were not counted. The counting itself is in the code (`backend.rs:327`). The review disposition of IN-03 names this case as the control. Run it on a commit with one parent, or compare an exact number.

The table in `immutable-metadata-diff.md` cites a6047f9 and run 53266275974. Its nine numbers equal those of 53270579298.

### Renames of a merged branch (`tests/renames.sh:123-125`)

Job `native-ignore`, packed 0 (IDs shortened, `...` marks left-out lines):

```
--- diff --summary -r 1a8dce45..0f4c72e8
R {x => y}
--- diff --summary --from 1a8dce45 --to 0f4c72e8
R {x => y}
--- diff --summary --from 0f4c72e8 --to 1a8dce45
R {y => x}
...
```

Packed 1:

```
--- diff --summary -r 02844583..29a53cb3
R {x => y}
--- diff --summary --from 02844583 --to 29a53cb3
R {x => y}
--- diff --summary --from 29a53cb3 --to 02844583
R {y => x}
...
```

Also `RENAMES_PASS packed=0`, `MERGE_RENAMES_PASS packed=0`, and both with `packed=1`.

### Staged merge (`tests/writable_projection.sh`)

```
--- status
Working copy changes:
R docs/{kept => moved}
D x
A z
Hint: The projection has staged edits that are not in `@` yet. ...
...
STAGED_MERGE_RENAME_PASS packed=0
...
STAGED_MERGE_RENAME_PASS packed=1
```

The same three change lines show after `log` saved the edits.

### Git comparison (`tests/metadata_diff.sh`)

```
compared 34 changes with Git, ab
compared 34 changes with Git, ba
GIT_ORACLE_PASS
```

It uses `git diff -M100% --no-rename-empty --raw`. The only mapping is that Git `T` is `M` for `diff` and `status`, folder records are left out, and a file and folder swap is read as its file side.

## Required Artifacts and Key Links

The GSD checks pass: 12 of 12 plan artifacts and 11 of 11 plan links.

One link passes for an old reason. Plan 02 says that `projection.rs` calls `tree_copy_records`. f580f2c removed that function. The chain is now: `get_tree_copy_records` in the patched `status` and `diff`, then `Store`, then `Backend`, then `SliceBackend::tree_copy_records` (`backend.rs:361`), then `renames::collect` and `pair`. It is wired, and the merge and range tests use it.

Data flow: rename records and the read count come from real trees and a real counter. Probes: none declared.

## Requirements Coverage

| Requirement | Status | Code | Test | Run |
|-------------|--------|------|------|-----|
| DIFF-01 | SATISFIED | `renames.rs:52,141`; `backend.rs:206,226,354,361` | `renames.sh:75,123-125,185`; `metadata_diff.sh:306-315` | 53270579298 |
| DIFF-02 | NEEDS HUMAN (`M` only) | `renames.rs:52`; `metadata_diff.rs:73,96` | `metadata_diff.sh:306-315` | 53270579298 |
| DIFF-03 | SATISFIED | `projection.rs:299,325`; patch: `workspace_helper_keeping_staged`, `staged_tree` | `writable_projection.sh:138-362` | 53270579298 |
| DIFF-04 | SATISFIED | `metadata_diff.rs:96-110` | `metadata_diff.sh:55-58,87` | 53270579298, 53270579336 |
| DIFF-05 | SATISFIED | No product code of this repository; `log` is Jujutsu's | `path_history.sh:70-92,107-121,140-176` | 53270579298 |
| DIFF-06 | NEEDS HUMAN (merges only) | `backend.rs:308,327`; `main.rs:644` | `diff_reads.sh:96-149` | 53270579298 |

No orphaned requirement. `REQUIREMENTS.md` already marks all six complete, also the two that wait for a person.

## Prohibitions

Test-tier. Each has a test that ran.

| Plan | Must not | Check | Verdict |
|------|----------|-------|---------|
| 01 | `status` or `diff` writes a commit or operation | Saved-state comparison, `STAGED_DIFF_PASS` | Holds |
| 01 | Staged view starts stale recovery | Refusals with `auto-update-stale=true`, `STAGED_REFUSAL_PASS` | Holds |
| 02 | A removed path disappears from a view | Equal, heads, roots, conflict and merge cases, `MERGE_RENAMES_PASS` | Holds |
| 03 | A script can take a partial result as complete | Empty output at a passed limit, unit test and `limited.jsonl` | Holds |

Judgment-tier. These verdicts are not authoritative. A person must confirm them.

| Plan | Must not | Verdict |
|------|----------|---------|
| 01 | Change `contract_expected.txt` to get a green run | Holds: no difference from `develop` |
| 02 | Save rename or copy data | Holds: records are computed on read |
| 03 | Hand-edit Git's result | Holds: the script reads Git's raw output |
| 04 | Claim speed or physical reads | Holds: "These numbers say nothing about speed" |
| 04 | Write a number without commit and run | Holds: the table names both |

## What No Test Proves

1. That symlink targets are counted (see `link-control`).
2. `status` or `diff` while the projection is mounted. They run after the unmount. Edits made through a writable mount are never viewed with them.
3. A staged change of the executable bit only, or a staged type change. `project-write` and `project-remove` take regular files only, so a symlink cannot be staged.
4. A staged move on a merge that resolved a conflict of its parents (the second case of review WR-01).
5. A merge with three or more parents.
6. That `status`, `diff` and `log` show adds and removals past a limit. Only the walk limit has a unit test.
7. Renames in merges, `log` or `show` compared with Git. The comparison uses plain trees and commits with one parent.
8. `diff-revisions` and read counts on packed-tree or pooled stores.
9. The words of the default `diff` output for a mode-only or type change. The template, summary and script formats are checked.
10. That `diff-revisions` refuses a conflicted commit.
11. A `diff` that reads content while `project-write` runs. `deferred-items.md` says that it can fail.
12. Content reads of `diff --git` or `--stat` for equal trees, of `log PATH`, and of a projection with staged edits.
13. The second read of the operation heads under the lock.

The path history lists are written by hand, not taken from Git.

Pooled overlays (`overlay-put` and the related commands) are not projected workspaces. `status` and `diff` do not show them.

## Test Quality Audit

| Test file | Requirement | Skipped | Circular | Assertion | Verdict |
|-----------|-------------|---------|----------|-----------|---------|
| `renames.sh` and unit tests of `renames.rs` | DIFF-01 | 0 | No | Exact lines | Good |
| `metadata_diff.sh` | DIFF-01, 02, 04 | 0 | No, Git is the independent result | Exact records | Good |
| `writable_projection.sh` | DIFF-03 | 0 | No | Behavior and saved bytes | Good |
| `path_history.sh` | DIFF-05 | 0 | No, lists written by hand | Exact lists | Good |
| `diff_reads.sh` | DIFF-06 | 0 | No | Exact 0 and "more than 0" | `link-control` too weak |

Disabled tests on requirements: 0. Circular patterns: 0. Insufficient assertions: 1 (warning). Rust tests: 19 and 79 passed, 0 failed, 0 ignored (run 53270579336).

### Decision Coverage

No trackable decisions in CONTEXT.md. The gate skipped (`total: 0`). Read by hand, the three user decisions (Git's rename rule, only v2, staged edits left staged) show in the code and tests above.

## Anti-Patterns and Notes

No `TBD`, `FIXME`, `XXX`, `TODO`, `HACK` or `PLACEHOLDER` in the added lines. `bash -n` passes on the test scripts.

| Note | Severity |
|------|----------|
| `link-control` passes without symlink counting | Warning |
| The stale message says to run `jj workspace update-stale`. That command also moves staged edits into a divergent commit. Recorded in `deferred-items.md` and the Phase 1 report | Warning |
| The measured table has no rows for `merge-control` and `link-control` | Info |
| The roadmap names the approved isolated runner for the measurement. The runs used here are GitHub-hosted | Info |
| `02-VALIDATION.md` is still `draft` with `nyquist_compliant: false` | Info |

## Human Verification Required

### 1. `M` in `status`

**Test:** Decide if `M` is enough for a type change and an executable-bit change.
**Expected:** Accept, or require the kind in `status`.
**Why human:** It is a reading of success criterion 1.

### 2. Tree and index writes

**Test:** Decide on the plan 01 wording.
**Expected:** Accept the rule in the document, or require a change.
**Why human:** The narrower rule is a choice.

### 3. Content reads on a merge

**Test:** Decide if the reads that join the parents of a merge are allowed.
**Expected:** Accept, or require no reads.
**Why human:** It is a reading of success criterion 4.

### 4. Messages

**Test:** Read these lines from run 53270579298.

- `Hint: The projection has staged edits that are not in `@` yet. The next command that saves the workspace, such as `slicevcs commit`, records them.`
- `Error: Cannot show staged edits: the repository has several operation heads` and `Hint: Run `slicevcs log --ignore-working-copy` once. It joins the operation heads and keeps the staged edits.`
- `Error: Cannot show staged edits for several heads that include `@``
- `Error: The working copy is stale (...)` and `Hint: Run `jj workspace update-stale` to update it.`

**Expected:** Each says what happened and what to do next.
**Why human:** Clarity needs a person (`02-01-PLAN.md`, human check).

### 5 to 9. Judgment-tier prohibitions

**Test:** Confirm the five rows of the judgment-tier table.
**Expected:** Each holds.
**Why human:** A verifier verdict is not enough for them.

---

_Verified: 2027-01-02T08:33:50Z_
_Verifier: Claude (gsd-verifier)_
