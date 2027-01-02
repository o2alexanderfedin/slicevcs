# Roadmap: SliceVCS

## Milestones

- 🚧 **v0.4.0 Local merge and recovery** - Phases 1-6 and 2.1 (in progress)

## Overview

This milestone lets a user compare, merge, rebase, revert and undo work locally, with explicit conflicts and no lost history. First the rules are written down and the risky cases are run on Linux (Phase 1). Status and diff then gain rename detection (Phase 2), and files keep their permissions, owner, times, attributes and ACLs (Phase 2.1). Merge needs both (Phase 3). Rewrite and recovery build on the merge rules (Phase 4), and the Git mirror is finished against both (Phase 5). License notices are independent (Phase 6). SliceVCS stays pre-alpha: no phase makes a production, performance or full compatibility claim.

## Phases

**Phase Numbering:**
- Integer phases (1, 2, 3): Planned milestone work
- Decimal phases (2.1, 2.2): Urgent insertions (marked with INSERTED)

- [x] **Phase 1: Contract** - Written rules, contract tests, hosted Rust tests and real Linux runs of the risky cases (#6) (completed 2027-01-01)
- [ ] **Phase 2: Status and diff** - Renames, tree diff, staged comparison and path history (#4)
- [ ] **Phase 2.1: File metadata** - Permissions, owner, group, times, extended attributes and POSIX ACLs are saved and restored (#95, #97) (INSERTED)
- [ ] **Phase 3: Merge** - Deterministic three-way merge with explicit conflicts, also in projected workspaces (#11)
- [ ] **Phase 4: Rewrite and recovery** - Rebase, duplicate, revert and undo with no lost history (#10)
- [ ] **Phase 5: Git mirror** - The mirror stays correct after merge, rewrite and undo, and its cost is measured (#71)
- [x] **Phase 6: Licenses** - Every third-party crate in a release package has its license notice (#65)

## Phase Details

### Phase 1: Contract
**Goal**: The rules that later phases depend on are written, tested and checked against real Linux runs
**Depends on**: Nothing (first phase)
**Requirements**: CONT-01, CONT-02, CONT-03, CONT-04, CONT-05, CONT-06
**Success Criteria** (what must be TRUE):
  1. A maintainer can read results from real Linux runs of four cases (conflict in a projected workspace, overlay after a rewrite, mirror after undo, interrupted rebase), with a yes or no on whether conflict markers in a projected workspace are practical (CONT-01)
  2. A contributor who opens a pull request that changes any file under `crates/` sees the hosted Rust tests run on it (CONT-02)
  3. A contributor can read one decision record with the rules for revision, workspace, conflict (including conflicted ancestors), publication and durability, what the file model cannot store, and the failure, migration and rollback rule for every store and workspace state format (CONT-03, CONT-06)
  4. A contributor can run the contract tests against a fake content store and against the pinned SliceFS on store formats 1, 4, 5 and 6, and they pass (CONT-04)
  5. A user who opens an unknown or incompatible store gets a clear refusal, and the store is unchanged (CONT-05)
**Plans**: 7/7 plans complete, one per wave (they share one branch, and a new push cancels older hosted runs)

Plans:
- [x] 01-01-PLAN.md — Hosted Rust tests and a first contract script on real FUSE, with a draft PR
- [x] 01-02-PLAN.md — Conflict marker prototype: yes or no, on an experiment branch
- [x] 01-03-PLAN.md — Four risky cases and five merge cases on Linux, with saved results
- [x] 01-04-PLAN.md — Content interface, fake store and one shared contract suite
- [x] 01-05-PLAN.md — Unit tests for unknown versions in the readers of saved state
- [x] 01-06-PLAN.md — Refusal of unknown stores and state through the command line, with proof that nothing changed
- [x] 01-07-PLAN.md — Decision record with the rule for every saved format

**Decision point**: If the Linux runs show that conflict markers in projected workspaces are impractical, the work returns to the user before MERG-06 or MERG-07 changes.

**Test environment**: The Linux runs and any real FUSE test need the approved isolated Linux runner. macOS cannot run FUSE.

**Planning notes**:
- Run the four cases before writing the rules that depend on them.
- Current code refuses conflicted trees in projected workspaces, so the answer on markers likely needs a throwaway prototype.
- The decision record must also say which side is "the user's own version" of a binary file (MERG-06), which merge settings are fixed (MERG-05), and what the NUL-byte check and exact-content rename detection do not catch.
- Repeat the upstream Jujutsu merge cases on `SliceBackend`.

### Phase 2: Status and diff
**Goal**: A user can see exactly what changed, between revisions and in staged work, including renames
**Depends on**: Phase 1
**Requirements**: DIFF-01, DIFF-02, DIFF-03, DIFF-04, DIFF-05, DIFF-06
**Success Criteria** (what must be TRUE):
  1. A user sees added, removed, modified, type and executable-bit changes for text, binary and symlink files in `status`, `diff` and `diff-revisions`, and sees a file renamed without content change as a rename; the results match an independent result (DIFF-01, DIFF-02)
  2. A user in a projected workspace can compare staged changes, and the staged changes are the same afterwards (DIFF-03)
  3. A script gets the same versioned machine-readable output every time for the same two revisions, and a user can list the commits that changed a given path; this list does not follow renames (DIFF-04, DIFF-05)
  4. A maintainer can see measured proof that diff reads no file content when tree identity is equal, including very wide and very deep folders (DIFF-06)
**Plans**: 4/4 plans executed, one per wave (they share one branch, and a new push cancels older hosted runs)

Plans:
- [x] 02-01-PLAN.md — Staged edits in `status` and `diff`: the Jujutsu patch with new pins, and a draft PR
- [x] 02-02-PLAN.md — Exact renames in `status`, `diff`, `log` and `show`, also in merges and staged edits
- [x] 02-03-PLAN.md — New script format of `diff-revisions` with renames, and a comparison with Git
- [x] 02-04-PLAN.md — Measured content reads, path history tests, and the finished PR

**Test environment**: Staged comparison needs real FUSE, and the wide and deep tree measurement is a heavy test. Both run on the approved isolated Linux runner.

**Planning notes**:
- Phase 3 reuses the rename detection from this phase, so put it where merge can call it.
- Rename detection covers exact content only (DIFF-F2 is later). Compute it on read; store no rename data.
- `diff-revisions` prints a constant zero for content reads today, so the test must measure reads.
- Phase 2.1 adds metadata changes to the v2 diff format before anything is released, so leave room for them.

### Phase 2.1: File metadata (INSERTED)
**Goal**: A file comes back with the permissions, owner, times, attributes and ACLs it was saved with, or the user is told what could not be restored
**Depends on**: Phase 2 (metadata changes are shown in the v2 diff format)
**Requirements**: PERM-01, META-01, META-02, META-03, META-04, META-05, META-06, META-07
**Success Criteria** (what must be TRUE):
  1. A user gets modes `600`, `640`, `444` and `755`, and a mode-only change, back after commit, switch, revert and reopen, and a private file is never readable by others at any moment during checkout (META-01, META-02)
  2. A user gets owner, group, times, the chosen extended attributes and POSIX ACLs back where the system allows it, and a message names each file and value that could not be saved or restored (META-03, META-04, PERM-01)
  3. A user sees metadata changes in `status`, `diff` and `diff-revisions`, and the same metadata in ordinary workspaces, projected mounts and staged edits (META-05)
  4. A user with an existing store can keep using it, an older SliceVCS refuses the new format instead of dropping the data, and the decision record has its failure, migration and rollback rule (META-06)
  5. A user is told what Git import, export and the mirror do with this data; nothing is dropped silently (META-07)
**Plans**: TBD

**Exists already** (checked in the code on 2027-01-01): nothing in SliceVCS. Projected mounts refuse a new file with a mode other than `644` or `755`.

**Origin**: Added on 2027-01-01. The user chose to fix #95 and #97 in v0.4.0 instead of only warning.

**Test environment**: Real FUSE, owner changes (root) and ACL tests run on the approved hosted Linux runner.

**Planning notes**:
- SliceFS already stores mode, owner, group, times and extended attributes for its own files, but SliceVCS passes it only file contents. Research first whether to reuse that metadata store or extend the SliceVCS tree format.
- Jujutsu's `TreeValue::File` has only an executable flag, and its checkout writes `644` or `755`. Research how metadata reaches its tree, checkout, snapshot and merge code.
- The metadata must be part of tree identity, or a metadata-only change would not be a change. DIFF-06 must stay true.
- Decide with the user: whether times count as a change (they differ on every checkout), how users and groups map on another machine, which attribute namespaces are saved, and how secrets in attributes are handled.
- Restoring an old ACL must not give back access that was later removed (#14).
- Define the metadata merge rules here; Phase 3 implements them.
- Hard links (#96), empty folders (#98) and non-UTF-8 names (#99) are not in this phase.

### Phase 3: Merge
**Goal**: A user gets the same result from the same merge every time, and every conflict the contract defines is shown and can be resolved or undone
**Depends on**: Phase 1, Phase 2 (merge needs rename detection to report rename/delete and rename/rename) and Phase 2.1 (metadata merge rules), plus the entry gate below
**Requirements**: MERG-01, MERG-02, MERG-03, MERG-04, MERG-05, MERG-06, MERG-07, MERG-08, MERG-09, IGNR-01
**Success Criteria** (what must be TRUE):
  1. A user who merges two different edits of a binary file (a NUL byte on any side) gets a conflict, also through `rebase` and `revert` (MERG-01)
  2. A user gets a conflict when one side renames a file without changing its content and the other side deletes it, or renames it to a different name (MERG-02, MERG-03)
  3. A user gets the documented result for separate edits, overlapping text, edit/delete, rename/edit, file/folder/symlink type change, executable bit and two merge bases, and the same merged tree whatever their personal merge settings are (MERG-04, MERG-05)
  4. A user in a projected workspace can open a conflicted commit (markers in text files, their own version of binary files), then resolve the conflict, or undo the merge and return to the exact earlier state (MERG-06, MERG-07)
  5. A user cannot publish or mirror a head that has an unresolved conflict in itself; conflicted ancestors are handled as the decision record defines (MERG-08)
  6. A user who merges different metadata changes to the same file gets the documented result, and never wider access than both sides allow without being told (MERG-09)
**Plans**: TBD

**Exists already** (checked in the code on 2027-01-01; plan only what is missing):
- Clean merges, text conflicts and the rename/edit conflict work on all four store formats (`tests/contract_merge_cases.sh`).
- `mirror sync` refuses a conflicted commit anywhere in the history that it converts. `publish-ref` checks only the commit that it publishes.
- Conflict markers worked in a throwaway prototype of a read-only mount. It is not merged.
- IGNR-01 is done (v0.3.2).

**Known limit** (accepted by the user on 2027-01-01): if one side renames and edits a file and the other deletes it, there is no conflict and the renamed file stays. Document and test this. #100 tracks the full behavior.

**Entry gate** (check before this phase starts):
- Done: PR #90 is merged and released in v0.3.2, so a user can control native tracking with `.slicevcsignore` (IGNR-01). This phase has no plan for IGNR-01. The binary conflict patch reuses the Jujutsu patch method of that PR.
- Done: the Phase 1 answer on conflict markers is yes.

**Test environment**: Projected workspace tests need real FUSE on the approved isolated Linux runner. Builds with the patched Jujutsu are heavy builds and run there too.

**Planning notes**:
- `new`, `rebase`, `revert`, `resolve` and `undo` already exist. Add no new merge command.
- The binary check belongs in the shared Jujutsu merge path and needs a new pin.
- Upstream Jujutsu reports no conflict for rename/delete and rename/rename, so new merge code is needed. Its merge code reads no copy records today. Research how rename detection reaches the shared merge path.
- A new projected workspace state format needs its refusal, migration and rollback rule added to the decision record (CONT-06).
- Issue #11 says conflicts cannot be committed. Jujutsu stores them by design, so publishing and mirroring are refused instead.
- Issue #11 depends on #2 and #15, which are open. Research recommends going on and adding the merge-base and bad-parent tests from #2.

### Phase 4: Rewrite and recovery
**Goal**: A user can rewrite and undo local work without losing commits, staged edits or untracked files
**Depends on**: Phase 3
**Requirements**: RCVR-01, RCVR-02, RCVR-03, RCVR-04, RCVR-05, RCVR-06, RCVR-07, RCVR-08, RCVR-09
**Success Criteria** (what must be TRUE):
  1. A user can rebase linear and merged history, copy a commit to another branch with `duplicate` (conflicts shown), and revert binary, rename and delete changes through a new commit; the original commits stay available by ID (RCVR-01, RCVR-02, RCVR-03)
  2. A user can undo and redo these operations and return a local bookmark to its earlier commit, and merge, rebase, revert and undo never lose untracked files (RCVR-04, RCVR-09)
  3. A user whose command process is interrupted finds, after restart, either the complete old state or the complete new state; power loss is not covered (RCVR-05)
  4. A user can rewrite local commits and gets a warning with recovery steps when a commit was already published or mirrored; publishing a bookmark to a commit that does not descend from its published head is refused without a separate explicit override (RCVR-06, RCVR-07)
  5. A user can list and read staged overlay edits after the base commit is rewritten or hidden (RCVR-08)
**Plans**: TBD

**Exists already** (checked in the code on 2027-01-01; plan only what is missing):
- Rebase, `undo`, `redo` and `op restore` are used in the contract tests, and old commits stay available by ID.
- `publish-ref` moves a bookmark only forward. There is no override.
- Interrupted rebases recovered in the tests, but can leave a second version of a commit.
- `duplicate` and `revert` come from Jujutsu. No SliceVCS test runs them.
- No command lists staged overlay edits, and no command warns before a published commit is rewritten.

**Test environment**: Interruption tests and overlay tests with real FUSE run on the approved isolated Linux runner.

**Planning notes**:
- Add no `cherry-pick` or `reset` command. Document `duplicate`, `undo` and the bookmark commands.
- `undo`, `op restore` and the bookmark commands skip the Jujutsu rewrite check, so the warning must cover them too.
- Jujutsu records the operation before it updates the working copy, so interruption tests must check both.
- Keep the `op abandon` and `util gc` blocks.
- Moving staged edits to a rewritten base is RCVR-F1, not in this milestone.

### Phase 5: Git mirror
**Goal**: A user's Git mirror stays correct after merge, rewrite and undo, or says clearly what to do
**Depends on**: Phase 4
**Requirements**: MIRR-01, MIRR-02, MIRR-03, MIRR-04, MIRR-05
**Success Criteria** (what must be TRUE):
  1. A user's mirror delivers correct Git history after a native merge (MIRR-01)
  2. A user whose mirrored history was rewritten, including by undo, sees a clear state and a recovery step, and Git history is never force-pushed (MIRR-02)
  3. A user's pending mirror work is replayed, or reported as superseded, after a rewrite and a restart (MIRR-03)
  4. A user is told before the sync when a rewrite would drop a force-added file from the mirror (MIRR-04)
  5. A maintainer can read measurements of full and incremental mirroring: time, objects, bytes, cache hits, disk, memory and network (MIRR-05)
**Plans**: TBD

**Exists already** (released since v0.3.0, checked in the code on 2027-01-01; plan only what is missing):
- Local mirror, remote push without force, durable retry, supervisor, and hosted tests for all of them. Issue #71 records a trial with a real GitHub repository.
- MIRR-01: `tests/git_native_mirror.sh` checks the parents of a mirrored merge in mode `full`.
- MIRR-02: after `undo`, `mirror sync` refuses and the Git ref does not move, but `mirror status` shows no problem (`tests/contract_mirror_undo.sh`).
- MIRR-03: replaced work is marked `superseded`. No test has a rewrite and a restart together.
- MIRR-04 and MIRR-05: nothing exists.

**Test environment**: Mirror acceptance runs and measurements run on the approved isolated Linux runner.

**Planning notes**:
- Research the open items of #71 before planning. The milestone research did not study them.
- Replay after native garbage collection waits on #3 (MIRR-F1), so #71 stays open or is split after this phase.

### Phase 6: Licenses
**Goal**: A user of a release package gets the license text for every third-party crate
**Depends on**: Nothing (independent, may run at any time)
**Requirements**: PACK-01, PACK-02, PACK-03
**Success Criteria** (what must be TRUE):
  1. A user of a release package finds the license text for every third-party crate, including `ratatui-termina`, `vtparse` and `wezterm-input-types` (PACK-01)
  2. A maintainer's packaging run fails when any crate has no notice, and SliceFS crates are accepted only through an explicit named group (PACK-02)
  3. A contributor gets hosted tests of the license check (PACK-03)
**Plans**: TBD

**Test environment**: Building a real release package is a heavy build and runs on the approved isolated Linux runner.

## Progress

**Execution Order:**
Phases 6 and 1 are complete. Then 2, 2.1, 3, 4, 5.

| Phase | Plans Complete | Status | Completed |
|-------|----------------|--------|-----------|
| 1. Contract | 7/7 | Complete    | 2027-01-01 |
| 2. Status and diff | 4/4 | In Progress | - |
| 2.1. File metadata | 0/TBD | Not started | - |
| 3. Merge | 0/TBD | Partly built, not planned | - |
| 4. Rewrite and recovery | 0/TBD | Partly built, not planned | - |
| 5. Git mirror | 0/TBD | Mostly built, not planned | - |
| 6. Licenses | PR #104 | Complete (v0.3.1) | 2027-01-01 |
