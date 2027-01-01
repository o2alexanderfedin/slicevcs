---
phase: 01-contract
verified: 2027-01-01T18:52:25Z
status: gaps_found
score: 29/31 must-haves verified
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
covered_digest: "v4:sha256:1f5cf36bd18e6a4400f3076c2e7ae3cfb3feabc67495e5e152dac79e82413288"
behavior_unverified: 0
overrides_applied: 0
gaps:
  - truth: "A contributor can read one decision record with the rules for revision, workspace, conflict (including conflicted ancestors), publication and durability, what the file model cannot store, and the failure, migration and rollback rule for every store and workspace state format (CONT-03, CONT-06)"
    status: failed
    reason: "The record has no rule for the working copy type of ordinary on-disk workspaces. PR #90 added slice-local-ignore-v1 (now the default of init-slice and import-git), kept the legacy type local, and added the explicit migration native-ignore-enable. The record was written (e82104a) before that change was merged into the branch (e396c8f) and was not updated. Evidence in code that is correct as it is: init-slice and import-git in crates/slicevcs-cli/src/main.rs create the new type, and enable_native_ignore in patches/jj-native-ignore.patch rewrites .jj/working_copy/type. Closing this gap is a document change."
    artifacts:
      - path: "docs/design/storage-and-vcs-contract.md"
        issue: "The row for .jj/working_copy/type lists only the two projected types and says Migration: None. Neither slice-local-ignore-v1 nor local appears anywhere in the record."
    missing:
      - "List local and slice-local-ignore-v1 as known working copy types, with their failure, migration (native-ignore-enable, explicit, no automatic downgrade) and rollback rule, and the evidence or the words 'not verified'"
      - "Say whether the other on-disk working copy state that Jujutsu writes beside that type file (tree state, checkout state) has a rule; no row names it today"
  - truth: "For every format, a maintainer can see which test or run shows the failure behavior, or that it is not verified (plan 07)"
    status: failed
    reason: "Same root cause: the on-disk working copy types have no row, so they have neither evidence nor the words 'not verified'."
    artifacts:
      - path: "docs/design/storage-and-vcs-contract.md"
        issue: "No row for local or slice-local-ignore-v1"
    missing:
      - "Add the row or rows with evidence, or 'not verified'"
human_verification:
  - test: "Decide whether 'not verified' alone is an acceptable failure rule in the row for commits, trees, symlinks, conflicts, operation store, operation heads and index."
    expected: "Accept it for the formats of the pinned Jujutsu, or ask for a stated failure behavior."
    why_human: "CONT-06 asks for a failure rule for every format. This row states none, and plan 07 allows the words 'not verified'."
  - test: "Read the record once. Compare the rules with your decisions in 01-CONTEXT.md, and read the Failure, Migration and Rollback columns."
    expected: "The rules match your decisions. The text for each format group is acceptable; RESEARCH proposed it and you have not seen it before."
    why_human: "Only the user can confirm that the rules are what they decided. The Migration and Rollback columns are proposed text that the user has not confirmed."
  - test: "Decide whether the marker verdict 'yes', shown for a fixed read-only mount only, is enough as the Phase 1 answer for projected workspaces."
    expected: "Accept it for the Phase 3 entry gate, or ask for a writable projected workspace prototype."
    why_human: "Success criterion 1 asks about a projected workspace. The prototype ran mount-revision only. The record states this limit."
  - test: "Read the refusal messages in the Contract on Linux log and decide whether the wording must change."
    expected: "Either accept the Jujutsu first line with the cause line, or ask for clearer text and assign a phase."
    why_human: "Clarity of an error message is a user judgment, and the record lists it as an open question."
  - test: "Judgment prohibition (plan 01): saved results must not show an expected outcome as an observed one; a step that did not run is marked as not run. unverified-prohibition, human review recommended."
    expected: "Confirm. The non-authoritative verdict of this verification is that it holds."
    why_human: "Judgment-tier prohibition; it needs explicit human resolution."
  - test: "Judgment prohibition (plan 03): the results file must not describe a present unsafe merge result as correct or wanted; it names the phase that changes it. unverified-prohibition, human review recommended."
    expected: "Confirm. The non-authoritative verdict of this verification is that it holds."
    why_human: "Judgment-tier prohibition; it needs explicit human resolution."
  - test: "Judgment prohibition (plan 07): the record must not present a later-phase rule as current behavior, and must not claim production readiness or safety after power loss. unverified-prohibition, human review recommended."
    expected: "Confirm. The non-authoritative verdict of this verification is that it holds."
    why_human: "Judgment-tier prohibition; it needs explicit human resolution."
---

# Phase 1: Contract Verification Report

**Phase Goal:** The rules that later phases depend on are written, tested and checked against real Linux runs
**Verified:** 2027-01-01T18:52:25Z
**Status:** gaps_found
**Re-verification:** No, initial verification

## Goal Achievement

The tests and the Linux runs hold up. I read the hosted logs of commit 037bfe5 and they show what the documents say. The written rules are not complete: one workspace state format, the one that every new ordinary workspace uses, has no rule.

### Observable Truths

Roadmap success criteria (SC) first, then the plan truths that add detail to them.

| # | Truth | Status | Evidence |
|---|-------|--------|----------|
| 1 | SC1: A maintainer can read results from real Linux runs of four cases (conflict in a projected workspace, overlay after a rewrite, mirror after undo, interrupted rebase), with a yes or no on whether conflict markers in a projected workspace are practical (CONT-01) | VERIFIED | Run 53181579399: CONTRACT_PASS for all six scripts, comparison step passed. Verdict "yes" with run 53161787337 (three PROTOTYPE pass lines). The verdict covers a fixed read-only mount only; see human item 3 |
| 2 | SC2: A contributor who opens a pull request that changes any file under `crates/` sees the hosted Rust tests run on it (CONT-02) | VERIFIED | `paths: crates/**`, no branch filter; run 53181579249 success on a pull_request event |
| 3 | SC3: A contributor can read one decision record with the rules for revision, workspace, conflict (including conflicted ancestors), publication and durability, what the file model cannot store, and the failure, migration and rollback rule for every store and workspace state format (CONT-03, CONT-06) | FAILED | No rule for `slice-local-ignore-v1` or `local`. See Gaps |
| 4 | SC4: A contributor can run the contract tests against a fake content store and against the pinned SliceFS on store formats 1, 4, 5 and 6, and they pass (CONT-04) | VERIFIED | Log: `content_contract::` fake_plain, fake_packed, slicefs_format_1, 4, 5, 6 all ok |
| 5 | SC5: A user who opens an unknown or incompatible store gets a clear refusal, and the store is unchanged (CONT-05) | VERIFIED | 50 distinct REFUSED lines; see "CONT-05 judgment" |
| 6 | A newer push cancels the older run, and the newest commit gets a complete run | VERIFIED | 53160075355 (4786b33) cancelled, 53160097258 (f089ba0) success |
| 7 | A maintainer can read what happens when a projected FUSE workspace gets a conflicted commit | VERIFIED | Results file and `conflict_projection` RESULT lines |
| 8 | A changed contract result makes the hosted job fail | VERIFIED | `diff -u` step; runs 53163997510, 53164586010 and 53165160311 concluded failure while new lines were not yet in the expected file |
| 9 | A document-only push to the pull request starts both workflows, and they pass | VERIFIED | f089ba0 changes only the results file: 53160097258 and 53160097183 success |
| 10 | The marker answer states its scope and what Phase 3 must still prove | VERIFIED | Present under the verdict |
| 11 | The answer comes from real FUSE and is compared with on-disk workspace files | VERIFIED | criterion_2 pass in run 53161787337 |
| 12 | No prototype code is in the product branch | VERIFIED | c060d7a is not an ancestor of HEAD; `projection_fuse.rs` unchanged; PR 106 closed without merge |
| 13 | Results of five merge cases on formats 1, 4, 5, 6 | VERIFIED | `contract_expected.txt` merge_cases lines; run passed the comparison |
| 14 | A maintainer can read what is on disk after an interrupted rebase, and whether a staged edit survives | VERIFIED | Table matches the KILL_ATTEMPT lines and saved results of run 53181579399 |
| 15 | The results file says whether the strace kill ran | VERIFIED | "Both kills ran"; the log shows both |
| 16 | Equal bytes give the same ID, and content is readable after reopen | VERIFIED | `suite` and `check_saved` after `SliceBackend::load`, tests ok |
| 17 | The suite passes with 8 test threads and with 1 | VERIFIED | Run 53181579270: parallel 30/30, serial 10/10, 41 totals of 64 passed |
| 18 | The fake holds content in memory and opens no SliceFS store | VERIFIED | `FakeContent` is a `Mutex<Vec<..>>`; test build only |
| 19 | Unknown pool, tree, workspace, checkpoint or mirror files are refused unchanged | VERIFIED | 16 `refuses_unknown_*` tests ok |
| 20 | An unknown mirror projection mode is refused | VERIFIED | `refuses_unknown_mirror_projection_mode` ok |
| 21 | A test shows that an extra field next to full or gitignore is ignored | VERIFIED | `extra_projection_field_is_ignored_today` ok |
| 22 | A second try refuses again and the store is unchanged | VERIFIED | Script loops two tries and compares manifests |
| 23 | Store versions 0, 2, 3 and 7 are refused | VERIFIED | `marker_version_*` on formats 1, 4, 5, 6 |
| 24 | An empty or missing marker is refused and not created | VERIFIED | `marker_empty`, `marker_missing`; script checks the file stays absent |
| 25 | After the original file is back, the store opens | VERIFIED | Manifest compare and `controls` after restore |
| 26 | Unknown projected workspace, overlay or import state is refused, file unchanged | VERIFIED | Seven REFUSED lines, `cmp` after each try |
| 27 | An unknown publication receipt name is ignored, and this is visible | VERIFIED | `IGNORED receipt_name format=1`; record says "ignored" |
| 28 | The record lists what the file model cannot store, with empty folders and hard links, and names the issues | VERIFIED | Table with #95 to #99 |
| 29 | The record says non-UTF-8 names and symlink targets cannot be stored | VERIFIED | Same table, #99 |
| 30 | The record says the operation is published before the working copy update, and what to do after an interruption | VERIFIED | "Workspace" and "After an interrupted rebase" |
| 31 | For every format, evidence or "not verified" (plan 07) | FAILED | Same root cause as truth 3 |

**Score:** 29/31 truths verified (0 present, behavior-unverified)

### Gaps Summary

There is one root cause.

- `init-slice` and `import-git` now create the working copy type `slice-local-ignore-v1` (`crates/slicevcs-cli/src/main.rs`).
- Older workspaces have `local`.
- `native-ignore-enable` is an explicit migration from `local` to the new type. It rewrites `.jj/working_copy/type`.
- The record row for `.jj/working_copy/type` lists only `slice-projected-readonly-v1` and `slice-projected-writable-v1`, and says "Migration: None".
- `docs/design/native-ignore.md` already says how to migrate and that there is no automatic downgrade, so the text to add exists.

The cause is merge order: the record (e82104a) came before the merge of `develop` with PR #90 (e396c8f). No later phase covers it: the Phase 3 note speaks of a new projected workspace format only.

Also for the user, not counted as a separate failure: the row for commits, trees, symlinks, conflicts, operation store, operation heads and index gives "not verified" as its whole Failure cell. It states no failure behavior. The `SFM1` row states one from code and marks it as not verified. Decide whether "not verified" alone is an acceptable failure rule for the upstream formats.

`01-VALIDATION.md` and `REQUIREMENTS.md` record CONT-06 as met. This verification does not agree.

### CONT-05 judgment

Met. Reasons:

- Each store, pool, tree and state input exits non-zero on both tries.
- The cause line names the unsupported thing, for example `Caused by: unsupported SliceVCS store format; refusing implicit migration` or `Unsupported commit backend type 'future-store'`.
- The store, pool and state files stay equal (type, mode, path, link target, file hash, empty folders), and the script first proves that the comparison can fail.
- The late outbox read is fixed: `sync` calls `outbox_at` before any Git effect, and the script checks the mirror folder (`mirror_outbox`).

Weak points, which do not fail the requirement:

- A store from a newer version is introduced as "The repository appears broken or inaccessible".
- No message says which version was found or what to do. Some name no file, such as `invalid projection state`.
- Read in the code, not run: `mirror status`, `enable` and `disable` (`main.rs`, `validate_policy_root`) check the format marker and `store/type`, not pool or tree files. `enable` and `disable` write the mirror policy outside the store.

### Required Artifacts

| Artifact | Status | Details |
|----------|--------|---------|
| `.github/workflows/rust-tests.yml` | VERIFIED | Runs `scripts/bootstrap.sh --test` on the exact head, and on push to develop |
| `.github/workflows/contract-linux.yml` | VERIFIED | Loops over the scripts, requires each pass line, compares RESULT lines |
| `tests/lib/contract.sh` and six `tests/contract_*.sh` | VERIFIED | All ran and passed on real Linux |
| `tests/contract_expected.txt` | VERIFIED | 881 lines, equal to the run |
| `crates/slicevcs-cli/src/backend.rs` | VERIFIED | `Content` traits used by the backend; shared suite substantive |
| Refusal unit tests | VERIFIED | 16 refusal tests and the ignored-field test |
| `docs/design/contract-linux-results.md` | VERIFIED | Four cases, merge cases, marker verdict |
| `docs/design/storage-and-vcs-contract.md` | INCOMPLETE | Exists, linked, 25 format rows; on-disk working copy types missing |

The GSD artifact check passed 16 of 16 plan artifacts. It does not check completeness of the table.

### Key Link Verification

The GSD key-link check passed 11 of 11 plan links (workflows to scripts and bootstrap, `chunks()` use, refusal script to error texts, architecture to record, record to results). All relative links in the two design documents resolve.

### Data-Flow Trace (Level 4)

Not applicable: no component renders data. The content path was checked by the shared suite on the real store.

### Behavioral Spot-Checks

No build or test was run locally, by instruction. Evidence is the hosted logs of commit 037bfe5, read directly.

| Behavior | Source | Result |
|----------|--------|--------|
| Locked Rust tests | Run 53181579249 | 19 and 64 passed, 0 failed, 0 ignored |
| Contract scripts | Run 53181579399 | Six CONTRACT_PASS, 50 REFUSED, 1 IGNORED, comparison passed |
| Threaded and serial repeats | Run 53181579270 | PASS |

HEAD differs from 037bfe5 in documents only.

### Probe Execution

No `probe-*.sh` is declared for this phase.

### Requirements Coverage

| Requirement | Plans | Status | Evidence |
|-------------|-------|--------|----------|
| CONT-01 | 01, 02, 03 | SATISFIED | Truths 1, 7, 13 to 15 |
| CONT-02 | 01, 04 | SATISFIED | Truth 2. It protects other pull requests once PR 105 is merged |
| CONT-03 | 07 | SATISFIED | All rule topics and file model limits are present |
| CONT-04 | 04 | SATISFIED | Truth 4 |
| CONT-05 | 05, 06 | SATISFIED | See judgment above |
| CONT-06 | 05, 06, 07 | BLOCKED | On-disk working copy types have no rule |

No orphaned requirement.

### Test Quality Audit

| Tests | Skipped | Assertion level | Note |
|-------|---------|-----------------|------|
| Content contract suite | 0 | Value | Tree, symlink and commit IDs compared with Jujutsu's SimpleBackend |
| Refusal unit tests | 0 | Value | Error text and unchanged bytes; the checkpoint reader has no text |
| `contract_refusal.sh` | 0 | Behavioral | Controls before and after; pinned count of 50 |
| Other contract scripts | 0 | Behavioral, characterization | Expected lines are captured from SliceVCS itself. That is the purpose: they pin present behavior and do not prove it correct |

### Decision Coverage

No trackable decisions in CONTEXT.md (the gate skipped).

### Anti-Patterns Found

No `TBD`, `FIXME`, `XXX`, `TODO` or placeholder marker in the checked phase files. No user path or real address in the design documents or contract scripts.

| Finding | Severity | Impact |
|---------|----------|--------|
| Three document commits (63856f9, 30f0ad5, 80e2f0e) are not on the pushed branch | Warning | The public pull request does not have the review, its disposition or the link to the run with 50 inputs |
| The results file names run 53165160311, which concluded failure at the comparison step only | Info | All five scripts of that run passed; a reader may be surprised |
| "Known exceptions today" sentence in the record has a broken list | Info | Wording only |

Recorded finding of the phase, outside its requirements: after an interrupted rebase, `update-stale` moves a staged edit into a divergent commit without naming the file. The record lists it as an open question for Phase 4.

### Human Verification Required

1. **Upstream formats row.** Accept "not verified" as the whole failure rule, or ask for a stated behavior.
2. **Proposed Migration and Rollback text, and the rules against your decisions.** Read the record and 01-CONTEXT.md. Expected: the rules match, and the proposed text is acceptable. The columns are not yet confirmed.
3. **Scope of the marker verdict.** Accept a "yes" for a fixed read-only mount as the Phase 1 answer, or ask for a writable projected workspace prototype.
4. **Refusal wording.** Accept the present messages or ask for clearer text.
5. **Prohibition, plan 01** (results show only what was observed). Non-authoritative verdict: holds; steps not run say "Not run". unverified-prohibition, human review recommended.
6. **Prohibition, plan 03** (unsafe merge results not described as correct). Non-authoritative verdict: holds; the text says "not safe enough" and names Phase 3. unverified-prohibition, human review recommended.
7. **Prohibition, plan 07** (no later rule shown as current; no production or power loss claim). Non-authoritative verdict: holds for the rules I read. unverified-prohibition, human review recommended.

---

_Verified: 2027-01-01T18:52:25Z_
_Verifier: Claude (gsd-verifier)_
