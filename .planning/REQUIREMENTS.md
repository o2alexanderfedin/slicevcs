# Requirements: SliceVCS

**Defined:** 2027-01-01
**Milestone:** v0.4.0 Local merge and recovery
**Core Value:** Saved history is never silently lost or changed: any committed state can be found, opened and verified byte for byte.

GitHub issues hold the full acceptance criteria. Each requirement names its issue.

## v1 Requirements

### Contract (#6)

- [x] **CONT-01**: A maintainer can read test results from real Linux runs for the risky cases: conflict in a projected workspace, overlay after a rewrite, mirror after undo, and interrupted rebase
- [x] **CONT-02**: A contributor gets hosted Rust tests on every pull request that changes any file under `crates/`
- [x] **CONT-03**: A contributor can read one decision record that defines revision, workspace, conflict, publication and durability rules, and what the file model cannot store (hard links, ACLs, full permissions, empty folders, non-UTF-8 names)
- [x] **CONT-04**: A contributor can run contract tests against both a fake content store and the pinned SliceFS, on store formats 1, 4, 5 and 6
- [x] **CONT-05**: A user who opens an unknown or incompatible store gets a clear refusal, and the store is unchanged
- [x] **CONT-06**: A maintainer can look up the failure, migration and rollback rule for every store and workspace state format

### Status and diff (#4)

- [x] **DIFF-01**: A user sees a file renamed without content change as a rename in `status`, `diff` and `diff-revisions`
- [x] **DIFF-02**: A user sees added, removed, modified, type and executable-bit changes correctly for text, binary and symlink files, checked against an independent result
- [x] **DIFF-03**: A user can compare staged changes in a projected workspace without changing or consuming them
- [x] **DIFF-04**: A script gets the same versioned machine-readable diff output for the same two revisions every time
- [x] **DIFF-05**: A user can list the commits that changed a given path
- [x] **DIFF-06**: A maintainer can see measured proof that diff reads no file content when tree identity is equal, including very wide and very deep folders

### Merge (#11)

- [ ] **MERG-01**: A user who merges two different edits of a binary file (a NUL byte on any side) gets a conflict, also through rebase and revert
- [ ] **MERG-02**: A user gets a conflict when one side renames a file without changing its content and the other deletes it
- [ ] **MERG-03**: A user gets a conflict when both sides rename the same file, without changing its content, to different names
- [ ] **MERG-04**: A user gets the documented result for every other case: separate edits, overlapping text, edit/delete, rename/edit, file/folder/symlink type change, executable bit, and two merge bases
- [ ] **MERG-05**: A user gets the same merged tree for the same inputs, whatever their personal merge settings are
- [ ] **MERG-06**: A user in a projected workspace can open a conflicted commit: text files show conflict markers and binary files show the user's own version
- [ ] **MERG-07**: A user can resolve a conflict inside a projected workspace, or undo the merge and return to the exact earlier state
- [ ] **MERG-08**: A user cannot publish or mirror a head that has an unresolved conflict in itself; the contract defines the rule for conflicted ancestors
- [ ] **MERG-09**: A user who merges different metadata changes to the same file gets the documented result, and never wider access than both sides allow without being told

### Rewrite and recovery (#10)

- [ ] **RCVR-01**: A user can rebase linear and merged history, and the original commits stay available by ID
- [ ] **RCVR-02**: A user can copy a commit to another branch (`duplicate`), with conflicts shown
- [ ] **RCVR-03**: A user can revert a commit, including binary, rename and delete changes, through a new commit
- [ ] **RCVR-04**: A user can undo and redo these operations and return a local bookmark to its earlier commit
- [ ] **RCVR-05**: A user whose command is interrupted finds either the complete old state or the complete new state after restart
- [ ] **RCVR-06**: A user can rewrite local commits freely, but gets a warning with recovery steps when the commit was already published or mirrored
- [ ] **RCVR-07**: A user cannot publish a bookmark to a commit that does not descend from its published head, unless a separate explicit override is given
- [ ] **RCVR-08**: A user can list and read staged overlay edits after the base commit is rewritten or hidden
- [ ] **RCVR-09**: A user never loses untracked files because of a merge, rebase, revert or undo

### Git mirror (#71)

- [ ] **MIRR-01**: A user's mirror delivers correct Git history after a native merge
- [ ] **MIRR-02**: A user whose mirrored history was rewritten gets a clear state and a recovery step, and Git history is never force-pushed
- [ ] **MIRR-03**: A user's pending mirror work is replayed, or reported as superseded, after a rewrite and a restart
- [ ] **MIRR-04**: A user is told when a rewrite would drop a force-added file from the mirror, before the sync happens
- [ ] **MIRR-05**: A maintainer can read measurements of full and incremental mirroring: time, objects, bytes, cache hits, disk, memory and network

### File metadata (#95, #97)

- [ ] **PERM-01**: A user gets a message, naming the files, when a permission or other metadata value cannot be saved or restored (for example an owner, without root)
- [ ] **META-01**: A user gets the full permission bits of a file back after commit, switch, revert and reopen, and a mode-only change is a change
- [ ] **META-02**: A private file is never readable by other users at any moment during checkout
- [ ] **META-03**: A user gets owner, group and times back where the system allows it
- [ ] **META-04**: A user gets the chosen extended attributes and POSIX ACLs back byte for byte
- [ ] **META-05**: A user sees metadata changes in `status`, `diff` and `diff-revisions`, and the same metadata in ordinary workspaces, projected mounts and staged edits
- [ ] **META-06**: A user with an existing store can keep using it; older versions refuse the new format instead of dropping the data
- [ ] **META-07**: A user is told what Git import, export and the mirror do with metadata that Git cannot store

### Ignore rules (#87)

- [ ] **IGNR-01**: A user can control native tracking with `.slicevcsignore` using Git-compatible rules, including on a real writable FUSE mount (PR #90, handled in another session)

### Packaging (#65)

- [x] **PACK-01**: A user of a release package finds the license text for every third-party crate, including `ratatui-termina`, `vtparse` and `wezterm-input-types`
- [x] **PACK-02**: A maintainer's packaging run fails when any crate has no notice; SliceFS crates are accepted only through an explicit named group
- [x] **PACK-03**: A contributor gets hosted tests of the license check

## Future Requirements

- **DIFF-F1**: Path history and blame that follow renames (#101)
- **DIFF-F2**: Rename detection when content also changed (#4)
- **DIFF-F3**: Paginated output (#4)
- **MERG-F1**: An edit follows a rename during merge, as in Git; today this is a reported conflict (#100)
- **MERG-F2**: Folder renames, and rename conflicts when the renamed file was also edited (#100)
- **MERG-F3**: Custom binary merge drivers (#11)
- **META-F2**: Hard links (#96)
- **META-F4**: Empty folders, and a report of skipped special files (#98)
- **META-F5**: File names and symlink targets that are not valid UTF-8 (#99)
- **RCVR-F1**: Move staged overlay edits to a rewritten base (#35)
- **MIRR-F1**: Replay after native garbage collection; waits on #3 (#71)

## Out of Scope

| Feature | Reason |
|---------|--------|
| Hard links, empty folders, special files and non-UTF-8 names | Jujutsu cannot store them; documented in the contract and tracked in #96, #98 and #99 |
| Blocking local commits that contain a conflict | Jujutsu stores conflicts by design; publishing and mirroring are refused instead |
| Server-side protected branches and verified users | Needs #5, #9, #14 and the rest of #15 |
| Remote sync and object access control (#9, #8) | Depend on #5 and #14 |
| Garbage collection and pruning (#3) | Stays disabled until retention is proven |
| Force-pushing a rewritten mirror | Would change published Git history |
| New `cherry-pick` or `reset` commands | `duplicate`, `undo` and bookmark commands already cover them |
| Power-loss guarantees | Only process interruption is tested |

## Traceability

| Requirement | Phase | Status |
|-------------|-------|--------|
| CONT-01 | Phase 1 | Complete |
| CONT-02 | Phase 1 | Complete |
| CONT-03 | Phase 1 | Complete |
| CONT-04 | Phase 1 | Complete |
| CONT-05 | Phase 1 | Complete |
| CONT-06 | Phase 1 | Complete |
| DIFF-01 | Phase 2 | Complete |
| DIFF-02 | Phase 2 | Complete |
| DIFF-03 | Phase 2 | Complete |
| DIFF-04 | Phase 2 | Complete |
| DIFF-05 | Phase 2 | Complete |
| DIFF-06 | Phase 2 | Complete |
| MERG-01 | Phase 3 | Pending |
| MERG-02 | Phase 3 | Pending |
| MERG-03 | Phase 3 | Pending |
| MERG-04 | Phase 3 | Pending |
| MERG-05 | Phase 3 | Pending |
| MERG-06 | Phase 3 | Pending |
| MERG-07 | Phase 3 | Pending |
| MERG-08 | Phase 3 | Pending |
| MERG-09 | Phase 3 | Pending |
| RCVR-01 | Phase 4 | Pending |
| RCVR-02 | Phase 4 | Pending |
| RCVR-03 | Phase 4 | Pending |
| RCVR-04 | Phase 4 | Pending |
| RCVR-05 | Phase 4 | Pending |
| RCVR-06 | Phase 4 | Pending |
| RCVR-07 | Phase 4 | Pending |
| RCVR-08 | Phase 4 | Pending |
| RCVR-09 | Phase 4 | Pending |
| MIRR-01 | Phase 5 | Pending |
| MIRR-02 | Phase 5 | Pending |
| MIRR-03 | Phase 5 | Pending |
| MIRR-04 | Phase 5 | Pending |
| MIRR-05 | Phase 5 | Pending |
| PERM-01 | Phase 2.1 | Pending |
| META-01 | Phase 2.1 | Pending |
| META-02 | Phase 2.1 | Pending |
| META-03 | Phase 2.1 | Pending |
| META-04 | Phase 2.1 | Pending |
| META-05 | Phase 2.1 | Pending |
| META-06 | Phase 2.1 | Pending |
| META-07 | Phase 2.1 | Pending |
| IGNR-01 | Phase 3 | Pending |
| PACK-01 | Phase 6 | Complete |
| PACK-02 | Phase 6 | Complete |
| PACK-03 | Phase 6 | Complete |

**Coverage:**
- v1 requirements: 47 total
- Mapped to phases: 47
- Unmapped: 0

IGNR-01 is an entry gate of Phase 3. PR #90 delivers it in another session; this roadmap plans no work for it.

---
*Requirements defined: 2027-01-01*
*Last updated: 2027-01-01 after adding Phase 2.1 (file metadata)*
