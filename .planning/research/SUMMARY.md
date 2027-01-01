# Project Research Summary

**Project:** SliceVCS, milestone v0.4.0 "Local merge and recovery"
**Domain:** Version control (Jujutsu subcommand host on SliceFS storage)
**Researched:** 2027-01-01
**Confidence:** MEDIUM. Source facts are strong. No researcher built or ran anything; five merge cases were run later on upstream Jujutsu (see "Verified by a run").

## Executive Summary

Most of the merge and recovery commands already exist. The pinned Jujutsu 0.48.0 gives this binary merge (`new A B`), `rebase`, `duplicate`, `revert`, `resolve`, `undo` and `op restore`. Do not write new merge or rebase commands. The work is to write the contract, test these commands, add exact-content renames, and make the commands safe with the Git mirror, overlays, published bookmarks and projected workspaces. No store format bump is needed. Decision 5 would change one state file, `projection.json`.

The largest risks come from reading the source. Merge has no binary check, so it can probably line-merge a binary file into bytes that neither side wrote. Nothing but tags and the root is protected from rewrite. A conflicted `@` in a projected workspace is refused after the operation is already published. A conflicted commit or a rewrite can block the Git mirror permanently.

Run a short spike on the isolated Linux runner first, then make the decisions in the #6 contract. If the spike confirms the binary merge problem, the recommended fix is a small patch to Jujutsu. That needs a new pin, so the user must decide.

**Scope note.** Research covered #4, #6, #10, #11 and #65. It did not cover the later additions:
- **#91:** PR #92 is merged into `develop`. No work is left to plan. `PROJECT.md` still lists it as Active.
- **#87:** PR #90 is an open draft, handled in another session. Track it only. Its effect on `status` and the mirror was not researched.
- **#71:** the files contain mirror behavior but no study of its open items. The synthesizer read the issue. Open items: measure full against incremental mirroring, and test replay of pending work after a history rewrite and native GC. Its third item, shipping v0.3.0, looks done: v0.3.0 is released and merged back into `develop`. Release binary qualification was not checked.

## Key Findings

### Recommended Stack

Add no crate and change no version (`STACK.md`). The exception is the possible Jujutsu patch in decision 1.

**Core technologies:**
- jj-lib, jj-core, jj-cli 0.48.0: diff, merge, rewrite, operation log, and the user commands.
- SliceFS 2.9.2: equal bytes give an equal `FileId`, so exact rename detection reads no file content.
- Rust 1.100.0: no change.
- Python standard library: license check in `scripts/release/package.py`.

### Expected Features

**Must have (table stakes):**
- Written contract with contract tests (#6).
- Renames shown by `status`, `diff` and `diff-revisions`.
- Tested merge, replay and undo in ordinary and projected workspaces.
- A divergent binary always conflicts.
- A guard for published bookmarks, or a clearly documented limit.
- Usable repository after an interrupted operation.
- A license notice for every crate, and a failing check.

**Should have (competitive):**
- Diff and rename detection that read only metadata.
- Conflicts stored in commits, with no `--continue` state.

**Defer (later than v0.4.0):**
- Similarity-based and directory renames.
- Rename-aware merge conflicts.
- Chunk-level merge, merge drivers, pagination.
- Hard links, ACLs, xattrs and ownership. The tree model does not have them.

Three issue phrases do not fit the Jujutsu model and need new wording: "staged changes" (#4), "conflicts cannot be committed" (#11), and hard link or ACL changes (#4, #11).

### Architecture Approach

Keep trees and commits unchanged. A conflict is several root trees on one commit. Compute renames on read and never store them. Put the merge safety rule in the shared merge path, not in a SliceVCS-only command. Backend, projection and mirror modules are private to the binary, so contract tests must be unit tests, or those modules must be exported.

**Major components:**
1. Contract record and backend tests, with a content seam and an in-memory fake (new).
2. Rename module, used by diff, status and `get_copy_records` (new).
3. Binary merge guard (new, in Jujutsu).
4. Protection and confirmation in the dispatch hook, plus an `immutable_heads()` default (new).
5. Projected workspace, overlay recovery and mirror rules (modified).
6. License check in the packaging script (modified).

### Critical Pitfalls

1. **Binary files merge as text.** Spike first. Then guard the shared path, so `rebase` and `revert` are covered too.
2. **Published history is not protected.** `publish-ref` is not branch protection. Guard `undo`, `op restore` and bookmark commands in the dispatch hook. They skip `check_rewritable`.
3. **Rewrite or undo breaks dependents.** The mirror blocks permanently, overlay publish refuses, and force-added files can drop from the mirror. Say so to the user before or after the command, and never force-push.
4. **A conflict can leave a projected workspace stuck.** Handle it in #11, because `new A B` already triggers it.
5. **Local green runs prove little.** macOS cannot run FUSE. The only Rust CI job is path-filtered. Add a Linux job for all of `crates/**`.

## Source Facts and Open Runs

### Verified in source

These are facts about code or packages, not about runtime results.

- The default dispatch hook blocks only `util gc` and `op abandon`.
- `get_copy_records` returns an empty stream, and merge code never reads copy records.
- Merge reads each conflicting file fully and merges by line, with no binary or size check.
- Default immutable heads are `trunk()`, tags and untracked remote refs. There are no remotes in this build.
- Jujutsu commits the operation before it updates the working copy. The projected working copy refuses conflicted trees.
- The mirror checks every unmapped ancestor for conflicts. `publish-ref` checks only the target.
- The mirror never forces a rewritten ref.
- Force-add records are keyed by commit ID.
- Overlay publish requires the operation head recorded at `overlay-init`.
- New files over 1 MiB are not tracked by default.
- No shell test runs `rebase`, `duplicate`, `revert`, `resolve`, `undo` or `op restore`.
- License notices: 12 crates have an empty list in v0.2.0 and v0.3.0. Nine are SliceFS crates whose licenses ship once under `third-party/slicefs`. The real gap is three: `ratatui-termina`, `vtparse`, `wezterm-input-types`.

### Verified by a run (upstream Jujutsu only)

Run on 2027-01-01 with the official Jujutsu 0.48.0 macOS release (commit `7c41378f`, the pinned version), synthetic files, default settings and Jujutsu's own Git-backed store. SliceVCS itself was not run, so repeat these on `SliceBackend`.

| Case | Result |
|---|---|
| Both sides edit separate parts of a binary file with NUL bytes | No conflict; the result contains both edits |
| A renames `x` to `y`, B deletes `x` | No conflict; `y` stays |
| A renames `x` to `y`, B renames `x` to `z` | No conflict; both `y` and `z` exist |
| A renames `x` to `y`, B edits `x` | Conflict |
| `describe` on a bookmarked commit, no remotes | Rewritten with no refusal; the bookmark moves |

This answers open runs 1 and 2 for upstream Jujutsu, except directory moves.

### Needs a run

1. Do two disjoint binary edits merge without a conflict?
2. What do rename/delete, rename/rename, rename/edit and directory moves produce?
3. Is a projected workspace stuck after `@` becomes conflicted? Which escape works?
4. What happens to an overlay after its base is rewritten or hidden?
5. What do `publish-ref` and the mirror do after undo or after a published bookmark moves?
6. Is a force-added file really left out after a rewrite?
7. Do `status` and `diff` show renames once copy records exist?
8. Do the Jujutsu commands work on store formats 1, 4, 5 and 6?
9. What is on disk after an interrupted rebase or merge?
10. Does the license check pass on a real v0.4.0 package?
11. Does a conflicted ancestor still block the mirror after a child resolves it?
12. With signing on, does a rebase produce commits that the mirror refuses?
13. Does `undo` leave a bookmark on a working-copy commit and block the sync?

## Where the Research Files Disagree

| Topic | Positions | This summary takes |
|---|---|---|
| Binary guard | STACK: test first, then choose; no version change. ARCHITECTURE, FEATURES: patch Jujutsu. PITFALLS: patch, upstream change, or check after each transaction | Test, then patch (decision 1) |
| Spike timing | ARCHITECTURE decides in the #6 phase but spikes before phases 3 and 4 | Spike before the decisions |
| Conflicted `@` in projection | ARCHITECTURE: accept it (state v3). PITFALLS: accept, or refuse before publish. FEATURES: use an ordinary workspace | Decision 5 |
| Rename conflicts in merge | ARCHITECTURE: detect in v0.4.0. Others: document and test | Decision 2 |
| History and blame that follow renames | STACK, ARCHITECTURE: in #4. FEATURES: later | Decision 4 |
| Similarity renames | FEATURES: do not build. PITFALLS: opt-in. STACK: requirements decide | Decision 3 |
| Conflicted ancestor blocks the mirror | STACK: needs a run. Others: verified in source | Check is verified; end behavior needs a run |
| One conflict rule for publish and mirror | PITFALLS: one shared check. ARCHITECTURE: expects no change to `ref_publication.rs` | Decision 6 |
| Protected heads | PITFALLS: derive from published and mirrored heads. ARCHITECTURE: configured names | Decision 7 |
| Overlay status and recovery | ARCHITECTURE, PITFALLS: v0.4.0. FEATURES: per-path status in v0.4.x | Decision 11 |
| Contract test reference | STACK: `SimpleBackend`, avoid Jujutsu test utilities. ARCHITECTURE: `test_backend.rs` may serve as a model | Use `SimpleBackend` |
| SliceFS license gap | FEATURES, ARCHITECTURE: not checked. STACK, PITFALLS: checked in published packages | 12 = 9 + 3 |
| Copyright lines | STACK read the crate commits. PITFALLS read `main` (low confidence) | Use the commit texts |

## Decisions for the User

"Waits on spike" means the recommendation can change after the run.

| # | Decision | Recommendation |
|---|---|---|
| 1 | How to make divergent binaries conflict | Small patch in the pinned Jujutsu (NUL byte in any side means conflict), new pin, offer it upstream. Check before the full read. This heuristic misses binaries with no NUL byte; the contract must say so. Waits on spike |
| 2 | Rename conflicts in merge | No new merge code. Document the result, pin it with tests, change #11 wording. Reconsider if the spike shows silent loss. Waits on spike |
| 3 | Rename detection level | Exact content, one-to-one matches only, empty files skipped. No similarity in v0.4.0 |
| 4 | Path history and blame that follow renames | Defer to v0.4.x and state the limit. Include only if #4 acceptance requires it |
| 5 | Conflicted `@` in a projected workspace | Accept and record it (`projection.json` v3), refuse reads and staging until resolved. The working copy cannot veto before publish. Older binaries refuse v3; to roll back, resolve, then write v2. Waits on spike |
| 6 | Conflicts in history | Allow in local history. Never in the ancestry of a published or mirrored head. One shared check for `publish-ref`, `overlay-publish` and `mirror sync`. This makes `publish-ref` stricter |
| 7 | What "protected" means | A local guard only: configured bookmark names, refusal of rewrite and backward moves, explicit override. Call it a guard, not security. Leave the rest of #15 open |
| 8 | Commands that move a mirrored bookmark back or sideways | Keep the no-force rule. Require confirmation and print the recovery: `redo`, or a new destination |
| 9 | Force-added file after a rewrite | Refuse the sync with a clear message. Do not change the policy schema. Waits on spike |
| 10 | #71 replay test after native GC depends on #3, which is outside this milestone | Test replay after rewrite only. Record the GC part as blocked on #3, and split it out or leave #71 open |
| 11 | Overlay after a rewrite | Add a staged-path listing and read access with a hidden base. Defer rebind. Waits on spike |
| 12 | New files over 1 MiB stay untracked | Keep the limit for now, show a clear warning, test renaming a large file |
| 13 | Merge settings that change results (`merge.hunk-level`, `merge.same-change`) | Fix both to the defaults in the contract |
| 14 | Roadmap says #4 and #11 depend on #2, and #10 and #11 on #15; both are open | Proceed. Add merge-base and bad-parent tests from #2. Take only the guard in decision 7 from #15 |
| 15 | Issue wording on staged changes, committed conflicts, hard links and ACLs | Reword the acceptance items in #4 and #11. Record "not represented" in the contract |
| 16 | How strict the license check is | Require a non-empty license file. Accept the SliceFS group explicitly by name. Use a version-pinned override table for the three crates. Fail on anything else |
| 17 | #87 if PR #90 is not merged when the rest is ready | Do not let it block the other phases. Decide at release time |

## Implications for Roadmap

### Phase 1: Spike, CI and contract (#6)
**Rationale:** Several decisions depend on runtime facts, and later phases depend on the decisions.
**Delivers:** Spike results (open runs 1 to 6), a Linux CI job, the contract record, refusal and migration matrix, content seam, backend tests on formats 1, 4, 5, 6, tests that pin current refusals.
**Addresses:** #6.
**Avoids:** Decisions based on guesses; unnoticed CI gaps.

### Phase 2: Status, diff and history (#4)
**Rationale:** The rename module is needed for status and diff, and helps merge messages.
**Addresses:** #4.
**Delivers:** Exact renames, `get_copy_records`, conflict records in diff output, staged comparison without a snapshot, new diff format name, empty read trace tests.
**Avoids:** Stored rename data; hidden payload reads. `diff-revisions` prints a constant zero for reads, so tests must measure.

### Phase 3: Merge (#11)
**Rationale:** Rewrite commands use the same merge path.
**Addresses:** #11.
**Delivers:** In order: binary guard; conflicted `@` in projection; rename behavior tests; conflict matrix with expected tree hashes; conflict rule for publish and mirror.
**Avoids:** Silent binary corruption, stuck workspace, unstable results.

### Phase 4: Rewrite and recovery (#10)
**Rationale:** Needs the merge rules from Phase 3.
**Addresses:** #10.
**Delivers:** Tests for `rebase`, `duplicate`, `revert`, `undo` and `op restore`; kill tests; protection and confirmation; overlay recovery. Owns the command-side guards: confirmation before a mirrored bookmark moves back or sideways. No `cherry-pick` or `reset` command: document the equivalents.
**Avoids:** Rewritten published history, lost staged edits. Keep the `op abandon` and `util gc` blocks.

### Phase 5: Git mirror completion (#71)
**Rationale:** Must come after merge and rebase rules are fixed.
**Addresses:** #71.
**Delivers:** Full against incremental measurements, replay tests after rewrite, mirror fixtures and acceptance after merge, rebase and undo, force-add handling, recovery documentation. The GC replay test waits on #3.
**Avoids:** Permanent `permanent` states with no next step; force push.

### Phase 6: License notices (#65)
**Rationale:** No dependency on other phases. Can run first or in parallel.
**Addresses:** #65.
**Delivers:** Checked-in texts, override table, failing check with the SliceFS exception, unit tests (no workflow or test calls `package.py` today).

### Outside the phases
#91 is done. #87 is tracked in another session.

### Phase Ordering Rationale
- Facts, then decisions, then code.
- #4 before #11 before #10 follows the roadmap chain and the shared merge path.
- #71 comes last because merge and rewrite behavior change what it must handle.
- The binary guard comes first in Phase 3 because later commands depend on it.

### Research Flags

Need deeper research:
- **Phase 1:** the spike; whether Jujutsu test utilities are usable.
- **Phase 3:** binary guard and pin change; projection state v3.
- **Phase 4:** overlay recovery and protection in the dispatch hook.
- **Phase 5:** #71 was not researched.

Can skip research:
- **Phase 2:** the method is described in `STACK.md`.
- **#65:** files, commits and hashes are listed in `STACK.md`.

## Confidence Assessment

| Area | Confidence | Notes |
|------|------------|-------|
| Stack | HIGH | Pinned source and published artifacts |
| Features | MEDIUM | Source is clear; runtime behavior is unverified |
| Architecture | MEDIUM | Refusals read in source; command sequences not run |
| Pitfalls | MEDIUM | Causes verified; many end results suspected |

**Overall confidence:** MEDIUM

### Gaps to Address
- All items under "Needs a run": spike in Phase 1, the rest in the phase that owns them.
- #71 open items: research before Phase 5.
- #87 effect on `status`, diff and mirror: check when PR #90 merges.
- Source line numbers differ slightly between files: check at planning time.
- The roadmap documents dependencies on #2 and #15 that stay open (decision 14).

## Sources

### Primary (HIGH confidence)
- SliceVCS source, tests and `docs/`.
- Jujutsu 0.48.0 (`7c41378f`) and SliceFS (`b09850e4`) pinned source.
- GitHub issues #2, #4, #6, #10, #11, #15, #65; #71 (read by the synthesizer).
- Published v0.2.0 and v0.3.0 inventories, crate archives, upstream license files at the crate commits.

### Secondary (MEDIUM confidence)
- Local `git-merge` manual (Git 2.50.1).

### Tertiary (LOW confidence)
- wezterm and ratatui license files on `main`.

Details: `STACK.md`, `FEATURES.md`, `ARCHITECTURE.md`, `PITFALLS.md` in this directory.

---
*Research completed: 2027-01-01*
*Ready for roadmap: yes, after the user reviews the decisions*
