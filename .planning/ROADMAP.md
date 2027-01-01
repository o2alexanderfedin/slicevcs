# Roadmap: SliceVCS

## Milestones

- 🚧 **v0.4.0 Local merge and recovery** - Phases 1-6 (in progress)

## Overview

This milestone lets a user compare, merge, rebase, revert and undo work locally, with explicit conflicts and no lost history. First the rules are written down and the risky cases are run on Linux (Phase 1). Status and diff then gain rename detection (Phase 2), which merge needs (Phase 3). Rewrite and recovery build on the merge rules (Phase 4), and the Git mirror is finished against both (Phase 5). License notices are independent (Phase 6). SliceVCS stays pre-alpha: no phase makes a production, performance or full compatibility claim.

## Phases

**Phase Numbering:**
- Integer phases (1, 2, 3): Planned milestone work
- Decimal phases (2.1, 2.2): Urgent insertions (marked with INSERTED)

- [ ] **Phase 1: Contract** - Written rules, contract tests, hosted Rust tests and real Linux runs of the risky cases (#6)
- [ ] **Phase 2: Status and diff** - Renames, tree diff, path history and a warning for permissions that cannot be restored (#4, part of #95)
- [ ] **Phase 3: Merge** - Deterministic three-way merge with explicit conflicts, also in projected workspaces (#11)
- [ ] **Phase 4: Rewrite and recovery** - Rebase, duplicate, revert and undo with no lost history (#10)
- [ ] **Phase 5: Git mirror** - The mirror stays correct after merge, rewrite and undo, and its cost is measured (#71)
- [ ] **Phase 6: Licenses** - Every third-party crate in a release package has its license notice (#65)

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
**Plans**: 2/7 plans executed, one per wave (they share one branch, and a new push cancels older hosted runs)

Plans:
- [x] 01-01-PLAN.md — Hosted Rust tests and a first contract script on real FUSE, with a draft PR
- [x] 01-02-PLAN.md — Conflict marker prototype: yes or no, on an experiment branch
- [ ] 01-03-PLAN.md — Four risky cases and five merge cases on Linux, with saved results
- [ ] 01-04-PLAN.md — Content interface, fake store and one shared contract suite
- [ ] 01-05-PLAN.md — Unit tests for unknown versions in the readers of saved state
- [ ] 01-06-PLAN.md — Refusal of unknown stores and state through the command line, with proof that nothing changed
- [ ] 01-07-PLAN.md — Decision record with the rule for every saved format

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
**Requirements**: DIFF-01, DIFF-02, DIFF-03, DIFF-04, DIFF-05, DIFF-06, PERM-01
**Success Criteria** (what must be TRUE):
  1. A user sees added, removed, modified, type and executable-bit changes for text, binary and symlink files in `status`, `diff` and `diff-revisions`, and sees a file renamed without content change as a rename; the results match an independent result (DIFF-01, DIFF-02)
  2. A user in a projected workspace can compare staged changes, and the staged changes are the same afterwards (DIFF-03)
  3. A script gets the same versioned machine-readable output every time for the same two revisions, and a user can list the commits that changed a given path; this list does not follow renames (DIFF-04, DIFF-05)
  4. A maintainer can see measured proof that diff reads no file content when tree identity is equal, including very wide and very deep folders (DIFF-06)
  5. A user who saves a file whose permissions cannot be restored (for example mode `600`, which comes back as `644`) gets a warning that names the file, and the save still happens (PERM-01)
**Plans**: TBD

**Test environment**: Staged comparison needs real FUSE, and the wide and deep tree measurement is a heavy test. Both run on the approved isolated Linux runner.

**Planning notes**:
- Phase 3 reuses the rename detection from this phase, so put it where merge can call it.
- Rename detection covers exact content only (DIFF-F2 is later). Compute it on read; store no rename data.
- `diff-revisions` prints a constant zero for content reads today, so the test must measure reads.
- PERM-01 is a warning only. Check every path that saves files. Full permission metadata is META-F1.

### Phase 3: Merge
**Goal**: A user gets the same result from the same merge every time, and every conflict the contract defines is shown and can be resolved or undone
**Depends on**: Phase 1 and Phase 2 (merge needs rename detection to report rename/delete and rename/rename), plus the entry gate below
**Requirements**: MERG-01, MERG-02, MERG-03, MERG-04, MERG-05, MERG-06, MERG-07, MERG-08, IGNR-01
**Success Criteria** (what must be TRUE):
  1. A user who merges two different edits of a binary file (a NUL byte on any side) gets a conflict, also through `rebase` and `revert` (MERG-01)
  2. A user gets a conflict when one side renames a file without changing its content and the other side deletes it, or renames it to a different name (MERG-02, MERG-03)
  3. A user gets the documented result for separate edits, overlapping text, edit/delete, rename/edit, file/folder/symlink type change, executable bit and two merge bases, and the same merged tree whatever their personal merge settings are (MERG-04, MERG-05)
  4. A user in a projected workspace can open a conflicted commit (markers in text files, their own version of binary files), then resolve the conflict, or undo the merge and return to the exact earlier state (MERG-06, MERG-07)
  5. A user cannot publish or mirror a head that has an unresolved conflict in itself; conflicted ancestors are handled as the decision record defines (MERG-08)
**Plans**: TBD

**Known limit** (accepted by the user on 2027-01-01): if one side renames and edits a file and the other deletes it, there is no conflict and the renamed file stays. Document and test this. #100 tracks the full behavior.

**Entry gate** (check before this phase starts):
- PR #90 is merged into `develop`, so a user can control native tracking with `.slicevcsignore` using Git-compatible rules, also on a real writable FUSE mount (IGNR-01). The binary conflict patch reuses that PR's Jujutsu patch method. Another session owns this work: this phase has no plan for IGNR-01 and does not touch that branch. The PR was an open draft on 2027-01-01.
- The Phase 1 answer on conflict markers is yes, or the user has decided what changes in MERG-06 and MERG-07.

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
Phase 6 runs first, because the published v0.3.0 package lacks three license texts. Then 1, 2, 3, 4, 5.

| Phase | Plans Complete | Status | Completed |
|-------|----------------|--------|-----------|
| 1. Contract | 2/7 | In Progress | - |
| 2. Status and diff | 0/TBD | Not started | - |
| 3. Merge | 0/TBD | Not started | - |
| 4. Rewrite and recovery | 0/TBD | Not started | - |
| 5. Git mirror | 0/TBD | Not started | - |
| 6. Licenses | PR #102 | In review | - |
