---
phase: 01-contract
verified: 2027-01-01T19:11:27Z
status: human_needed
score: 31/31 must-haves verified
covered_files:
  - ".github/workflows/contract-linux.yml"
  - ".github/workflows/rust-tests.yml"
  - ".planning/phases/01-contract/01-01-PLAN.md"
  - ".planning/phases/01-contract/01-01-SUMMARY.md"
  - ".planning/phases/01-contract/01-02-PLAN.md"
  - ".planning/phases/01-contract/01-02-SUMMARY.md"
  - ".planning/phases/01-contract/01-03-PLAN.md"
  - ".planning/phases/01-contract/01-03-SUMMARY.md"
  - ".planning/phases/01-contract/01-04-PLAN.md"
  - ".planning/phases/01-contract/01-04-SUMMARY.md"
  - ".planning/phases/01-contract/01-05-PLAN.md"
  - ".planning/phases/01-contract/01-05-SUMMARY.md"
  - ".planning/phases/01-contract/01-06-PLAN.md"
  - ".planning/phases/01-contract/01-06-SUMMARY.md"
  - ".planning/phases/01-contract/01-07-PLAN.md"
  - ".planning/phases/01-contract/01-07-SUMMARY.md"
  - "crates/slicevcs-cli/src/backend.rs"
  - "crates/slicevcs-cli/src/gitlink_tree.rs"
  - "crates/slicevcs-cli/src/guarded_refs/durable.rs"
  - "crates/slicevcs-cli/src/main.rs"
  - "crates/slicevcs-cli/src/native_git.rs"
  - "crates/slicevcs-cli/src/native_git/projection_policy.rs"
  - "crates/slicevcs-cli/src/native_git/remote.rs"
  - "crates/slicevcs-cli/src/native_git/worker.rs"
  - "crates/slicevcs-cli/src/native_ignore_tests.rs"
  - "crates/slicevcs-cli/src/pack_pin.rs"
  - "crates/slicevcs-cli/src/packed_trees.rs"
  - "crates/slicevcs-cli/src/pool.rs"
  - "crates/slicevcs-cli/src/projection.rs"
  - "crates/slicevcs-cli/src/retention.rs"
  - "docs/architecture.md"
  - "docs/design/contract-linux-results.md"
  - "docs/design/native-ignore.md"
  - "docs/design/storage-and-vcs-contract.md"
  - "patches/jj-native-ignore.patch"
  - "tests/contract_conflict_projection.sh"
  - "tests/contract_expected.txt"
  - "tests/contract_interrupted_rebase.sh"
  - "tests/contract_merge_cases.sh"
  - "tests/contract_mirror_undo.sh"
  - "tests/contract_overlay_rewrite.sh"
  - "tests/contract_refusal.sh"
  - "tests/lib/contract.sh"
  - "tests/native_ignore.sh"
covered_digest: "v4:sha256:99940e723d24524b47d87121ad169721066bff8f11f0532d3f763aa8adf6fe34"
behavior_unverified: 0
overrides_applied: 0
re_verification:
  previous_status: gaps_found
  previous_score: 29/31
  gaps_closed:
    - "One decision record with the failure, migration and rollback rule for every store and workspace state format (CONT-03, CONT-06)"
    - "For every format, evidence or the words 'not verified' (plan 07)"
  gaps_remaining: []
  regressions: []
human_verification:
  - test: "Read the record once. Compare the rules with your decisions in 01-CONTEXT.md, and read the Failure, Migration and Rollback columns."
    expected: "The rules match your decisions. The text for each format group is acceptable; RESEARCH proposed it and you have not seen it before."
    why_human: "Only the user can confirm that the rules are what they decided. The Migration and Rollback columns are proposed text that the user has not confirmed."
  - test: "Decide whether 'not verified' alone is an acceptable failure rule in the row for the formats of the pinned Jujutsu (commits, trees, operation store, checkout, tree_state and the rest of that row)."
    expected: "Accept it, or ask for a stated failure behavior."
    why_human: "CONT-06 asks for a failure rule for every format. This row states that the behavior was not verified, which plan 07 allows."
  - test: "Decide whether the marker verdict 'yes', shown for a fixed read-only mount only, is enough as the Phase 1 answer for projected workspaces."
    expected: "Accept it for the Phase 3 entry gate, or ask for a writable projected workspace prototype."
    why_human: "Success criterion 1 asks about a projected workspace. The prototype ran mount-revision only. The record states this limit."
---

# Phase 1: Contract Verification Report

**Phase Goal:** The rules that later phases depend on are written, tested and checked against real Linux runs
**Verified:** 2027-01-01T19:11:27Z
**Status:** human_needed (complete with 3 flagged prohibitions)
**Re-verification:** Yes, after gap closure

## Goal Achievement

The gap of the first verification is closed. No gap remains. Three decisions wait for the user.

### Gap Closure

The record now has a row for the working copy type of on-disk workspaces. I compared it with the code:

| Statement in the row | Check | Result |
|----------------------|-------|--------|
| `slice-local-ignore-v1` is the default | `main.rs`: `init-slice` and `import-git` use `NativeIgnoreWorkingCopyFactory` | Holds |
| `local` is older, or `init-slice --legacy-git-ignore` | `main.rs`; `tests/native_ignore.sh` checks the type | Holds |
| `native-ignore-enable` changes `local` to the new type | `enable_native_ignore` in `patches/jj-native-ignore.patch` replaces the `type` file | Holds |
| No snapshot, no history change | The patch takes none; the script compares operation heads and the `checkout` file | Holds |
| Later snapshots can add files that only `.gitignore` excluded | The script commits `old-artifact` after the migration; `docs/design/native-ignore.md` says the same | Holds |
| The migration run passed | Run 53181579218: `NATIVE_IGNORE_EXPLICIT_MIGRATION_PASS` for plain and packed trees | Holds |
| No way back to `local` | The patch has no downgrade; the design note says there is none | Holds (read in the code) |
| An unknown on-disk name is refused | The row says this was run for a projected workspace only | Stated as not run |

The Jujutsu row now names the `checkout` and `tree_state` files.

### Other Saved Formats

I listed the versioned and deserialized types in `crates/slicevcs-cli/src`, and read the file writes of the merged change (`main.rs`, the patch). `authorization.rs` keeps its policy in memory only. Each SliceVCS state format has a row; the table has 26 rows. The merge of `develop` added one state format, the working copy type above.

Not counted as store or workspace state: lock files, transient files inside the scratch folders, and `EXPORT_INCOMPLETE` in a Git export destination. The Jujutsu row is a group and does not list each Jujutsu file.

### Observable Truths

| # | Truth | Status | Evidence |
|---|-------|--------|----------|
| 1 | SC1: A maintainer can read results from real Linux runs of four cases (conflict in a projected workspace, overlay after a rewrite, mirror after undo, interrupted rebase), with a yes or no on whether conflict markers in a projected workspace are practical (CONT-01) | VERIFIED | Run 53184318126: six CONTRACT_PASS, comparison passed. Verdict "yes" from run 53161787337, for a fixed read-only mount only (human item 3) |
| 2 | SC2: A contributor who opens a pull request that changes any file under `crates/` sees the hosted Rust tests run on it (CONT-02) | VERIFIED | `paths: crates/**`, no branch filter; run 53184318165 |
| 3 | SC3: A contributor can read one decision record with the rules for revision, workspace, conflict (including conflicted ancestors), publication and durability, what the file model cannot store, and the failure, migration and rollback rule for every store and workspace state format (CONT-03, CONT-06) | VERIFIED | See Gap Closure and Other Saved Formats. Human items 1 and 2 |
| 4 | SC4: A contributor can run the contract tests against a fake content store and against the pinned SliceFS on store formats 1, 4, 5 and 6, and they pass (CONT-04) | VERIFIED | Six `content_contract` tests ok in run 53184318165 |
| 5 | SC5: A user who opens an unknown or incompatible store gets a clear refusal, and the store is unchanged (CONT-05) | VERIFIED | 50 distinct REFUSED lines, no FINDING, run 53184318126 |
| 6 | A newer push cancels the older run, and the newest commit gets a complete run | VERIFIED | 53160075355 cancelled, 53160097258 success |
| 7 | A maintainer can read what happens when a projected FUSE workspace gets a conflicted commit | VERIFIED | Results file and saved lines |
| 8 | A changed contract result makes the hosted job fail | VERIFIED | Run 53165160311 failed at the comparison step only; also 53163997510 and 53164586010 |
| 9 | A document-only push to the pull request starts both workflows, and they pass | VERIFIED | f089ba0: 53160097258 and 53160097183 |
| 10 | The marker answer states its scope and what Phase 3 must still prove | VERIFIED | Under the verdict |
| 11 | The answer comes from real FUSE and is compared with on-disk workspace files | VERIFIED | criterion_2 pass |
| 12 | No prototype code is in the product branch | VERIFIED | c060d7a is not in the branch; PR 106 closed without merge |
| 13 | Results of five merge cases on formats 1, 4, 5, 6 | VERIFIED | Saved lines; comparison passed |
| 14 | A maintainer can read what is on disk after an interrupted rebase, and whether a staged edit survives | VERIFIED | Table and saved lines; KILL_ATTEMPT values agree |
| 15 | The results file says whether the strace kill ran | VERIFIED | Both ran |
| 16 | Equal bytes give the same ID, and content is readable after reopen | VERIFIED | Shared suite |
| 17 | The suite passes with 8 test threads and with 1 | VERIFIED | Run 53181579270 (crates unchanged since); 53184318144 success |
| 18 | The fake holds content in memory and opens no SliceFS store | VERIFIED | `FakeContent`, test build only |
| 19 | Unknown pool, tree, workspace, checkpoint or mirror files are refused unchanged | VERIFIED | 16 `refuses_unknown_*` tests ok |
| 20 | An unknown mirror projection mode is refused | VERIFIED | Named test ok |
| 21 | A test shows that an extra field next to full or gitignore is ignored | VERIFIED | Named test ok |
| 22 | A second try refuses again and the store is unchanged | VERIFIED | Two tries, manifests compared |
| 23 | Store versions 0, 2, 3 and 7 are refused | VERIFIED | `marker_version_*` |
| 24 | An empty or missing marker is refused and not created | VERIFIED | `marker_empty`, `marker_missing` |
| 25 | After the original file is back, the store opens | VERIFIED | Controls after restore |
| 26 | Unknown projected workspace, overlay or import state is refused, file unchanged | VERIFIED | Seven REFUSED lines |
| 27 | An unknown publication receipt name is ignored, and this is visible | VERIFIED | `IGNORED receipt_name` |
| 28 | The record lists what the file model cannot store, with empty folders and hard links, and names the issues | VERIFIED | Table with #95 to #99 |
| 29 | The record says non-UTF-8 names and symlink targets cannot be stored | VERIFIED | #99 row |
| 30 | The record says the operation is published before the working copy update, and what to do after an interruption | VERIFIED | Workspace section |
| 31 | For every format, evidence or "not verified" (plan 07) | VERIFIED | The new row names `contract_refusal` and says what was not run |

**Score:** 31/31 truths verified (0 present, behavior-unverified)

### Regression Check

Files changed since the first verification, outside planning documents:

| File | Change | Check |
|------|--------|-------|
| `.github/workflows/contract-linux.yml` | `sed` hides the work folder | `pipefail` is set, so a script failure still fails the step. Run 53184318126 is green, and its script output shows `[work]`. The one remaining folder path is an input of the upload action |
| `tests/contract_refusal.sh` | `log` uses an explicit template | Still 50 refused and 1 ignored |
| `docs/design/storage-and-vcs-contract.md` | New row, row names, one link, one mark | Relative links resolve |

`crates`, `patches` and `contract_expected.txt` are unchanged since 037bfe5. Commits after bfc9417 change documents only.

### Advisory (New Scope, Unevidenced)

None.

### Required Artifacts and Key Links

The GSD checks pass: 16 of 16 plan artifacts and 11 of 11 plan links. The record is now VERIFIED.

### Behavioral Spot-Checks

No build or test was run locally, by instruction. Hosted logs, read directly:

| Behavior | Source | Result |
|----------|--------|--------|
| Locked Rust tests | Run 53184318165 | 19 and 64 passed, 0 failed, 0 ignored |
| Contract scripts | Run 53184318126 | Six CONTRACT_PASS, 50 REFUSED, 1 IGNORED |
| Mirror and native ignore workflows | Runs 53184318144, 53184318129 | success |

Data-flow trace: not applicable. Probes: none declared.

### Requirements Coverage

| Requirement | Plans | Status | Evidence |
|-------------|-------|--------|----------|
| CONT-01 | 01, 02, 03 | SATISFIED | Truths 1, 7, 13 to 15 |
| CONT-02 | 01, 04 | SATISFIED | Truth 2. It protects other pull requests once PR 105 is merged |
| CONT-03 | 07 | SATISFIED | Truth 3 |
| CONT-04 | 04 | SATISFIED | Truth 4 |
| CONT-05 | 05, 06 | SATISFIED | See below |
| CONT-06 | 05, 06, 07 | SATISFIED | Truths 3 and 31; human item 2 |

No orphaned requirement.

**CONT-05 "clear refusal": met.** The `Caused by` or `Error` line names the unsupported thing, both tries fail, and the checked files stay equal. Wording is weak in places: a newer store is first called "broken or inaccessible", no message says what to do, and some name no file or version.

### Flagged Prohibitions

Judgment-tier prohibitions. The verdicts are not authoritative. unverified-prohibition, human review recommended.

| Plan | Must not | Verdict |
|------|----------|---------|
| 01 | Show an expected outcome as an observed one | Holds; steps not run say so |
| 03 | Describe an unsafe merge result as correct or wanted | Holds; the text names Phase 3 |
| 07 | Show a later-phase rule as current, or claim production or power loss safety | Holds for the rules read |

### Test Quality Audit

No disabled test (0 ignored). The content suite compares IDs with Jujutsu's SimpleBackend. The contract scripts other than the refusal script are characterization tests: they pin present behavior and do not prove it correct.

### Decision Coverage

No trackable decisions in CONTEXT.md (the gate skipped).

### Anti-Patterns and Notes

No `TBD`, `FIXME`, `XXX`, `TODO` or placeholder marker in the changed files.

| Note | Severity |
|------|----------|
| The record calls the whole Migration column proposed text, but the on-disk row describes an existing command | Info |
| Commit e6c5e20 (documents only) is not on the pushed branch | Info |
| Refusal wording is an open question in the record, with no phase assigned. It does not block CONT-05 | Info |
| After an interrupted rebase, `update-stale` moves a staged edit into a divergent commit without naming the file. Recorded as an open question for Phase 4 | Info |

### Human Verification Required

### 1. Record against your decisions

**Test:** Read the record once. Compare the rules with your decisions in 01-CONTEXT.md, and read the Failure, Migration and Rollback columns.
**Expected:** The rules match your decisions. The text for each format group is acceptable; RESEARCH proposed it and you have not seen it before.
**Why human:** Only the user can confirm that the rules are what they decided. The Migration and Rollback columns are not yet confirmed.

### 2. Jujutsu formats row

**Test:** Decide whether "not verified" alone is an acceptable failure rule for the formats of the pinned Jujutsu.
**Expected:** Accept it, or ask for a stated failure behavior.
**Why human:** CONT-06 asks for a failure rule for every format. This row says the behavior was not verified, which plan 07 allows.

### 3. Marker verdict scope

**Test:** Decide whether a "yes" for a fixed read-only mount is enough as the Phase 1 answer for projected workspaces.
**Expected:** Accept it for the Phase 3 entry gate, or ask for a writable projected workspace prototype.
**Why human:** Success criterion 1 asks about a projected workspace. The prototype ran `mount-revision` only.

---

_Verified: 2027-01-01T19:11:27Z_
_Verifier: Claude (gsd-verifier)_
