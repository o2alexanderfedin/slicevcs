# Phase 1: Contract - Context

**Gathered:** 2027-01-01
**Status:** Ready for planning

<domain>
## Phase Boundary

Write, test and check the rules that later phases depend on (#6): four risky cases run on real Linux, hosted Rust tests for every change under `crates/`, one decision record, contract tests on a fake content store and on the pinned SliceFS, and tested refusal of unknown stores. This phase does not add merge, rename, rewrite or mirror features. It records what must change and proves current behavior.

</domain>

<decisions>
## Implementation Decisions

### Test environment
- GitHub-hosted Ubuntu 24.04 machines are the approved isolated runner for all of v0.4.0 (user, 2027-01-01). Logs are public, so use synthetic data only. Run no heavy build on the Mac.

### Conflicts in shared history
- Refuse both publishing and mirroring when the head, or any commit in its history, has an unresolved conflict stored in it, even if a later commit resolves it — **Reversibility:** costly — it is a published contract, and `publish-ref` becomes stricter than today (it checks only the target). The user moves the fix into the conflicted commit first. Phase 1 writes the rule; Phase 3 (MERG-08) implements it.

### Workspace state format
- Write `projection.json` version 3 only while the workspace has an open conflict, and return to version 1 or 2 when the conflict is resolved or the merge is undone — **Reversibility:** costly — it is a saved format, and older SliceVCS versions refuse version 3. Phase 1 writes the rule; Phase 3 implements it.

### Already decided by the user (earlier, "match Git")
- A divergent binary file (NUL byte on any side) is a conflict, through a patch to the pinned Jujutsu (Phase 3).
- Rename/delete and rename/rename are conflicts for unchanged content only; #100 tracks the rest.
- Local rewrites are allowed with a warning; publishing and mirroring are guarded; never force-push.
- Projected workspaces open conflicted commits and show markers, if the Linux runs show that this is practical. If not, return to the user.

### Decided autonomously
- [Conflict rules] Q: "Which side is the user's own version of a binary file?" → Selected: "The first side of the conflict: the first parent in a merge, the destination in a rebase, as Git's 'ours'" — only text in the record until Phase 3
- [Conflict rules] Q: "Which merge settings are fixed?" → Selected: "merge.hunk-level=line and merge.same-change=accept, the defaults, which also match Git" — only text in the record until Phase 3
- [Linux runs] Q: "How are the four risky cases run?" → Selected: "Repeatable shell scripts under tests/, run by a hosted workflow, with results saved in the repository" — scripts can be changed or removed
- [Linux runs] Q: "How is the conflict marker question answered?" → Selected: "A throwaway prototype that is run on real FUSE but not merged into product code" — nothing depends on it
- [Hosted tests] Q: "What runs on a pull request?" → Selected: "The locked Rust test suite for any change under crates/, Cargo.toml, Cargo.lock, rust-toolchain.toml or scripts/bootstrap.sh" — one workflow file
- [Contract tests] Q: "Where is the boundary for the fake store?" → Selected: "A small crate-private content interface inside the backend; the in-memory fake exists only in test builds; one shared test suite runs on both" — private code, no stored data changes
- [Contract tests] Q: "Which reference gives the expected results?" → Selected: "Jujutsu's own SimpleBackend where identity can be compared, else fixed expected values" — test code only
- [Record] Q: "Where is the decision record?" → Selected: "docs/design/storage-and-vcs-contract.md, linked from docs/architecture.md" — one document
- [Record] Q: "How are migrations handled?" → Selected: "State today's rule: no automatic upgrade, unknown versions are refused unchanged, and every new version needs a written failure, migration and rollback rule first" — records existing behavior and project constraints

</decisions>

<code_context>
## Existing Code Insights

### Reusable Assets
- `crates/slicevcs-cli/src/store_format.rs`: markers for formats 1, 4, 5, 6, fail-closed validation and unit tests.
- `crates/slicevcs-cli/src/backend.rs`: `SliceBackend`; content access is `write_file`, `read_file`, `StreamReader`; packed trees use `ChunkStore` directly.
- `crates/slicevcs-cli/src/projection.rs`: state versions 1 and 2; `save` and `select` refuse conflicted trees.
- `tests/smoke.sh`, `tests/projection_smoke.sh`, `tests/format_guard.sh`: patterns for fixtures, FUSE mount and refusal checks.
- `.github/workflows/native-git-mirror.yml`: working hosted build. `release-qualification.yml` on `hotfix/v0.3.1`: hosted real FUSE tests (it will reach `develop` with the back-merge).

### Established Patterns
- Unit tests sit at the end of each module. Shell tests need `BIN` and `WORKROOT` and print a `PASS` line.
- Design notes are in `docs/design/` in kebab-case. Match the style of the edited file; no repository-wide formatting.

### Integration Points
- The dispatch hook `guard_native_maintenance` in `main.rs` runs before any Jujutsu command.
- The mirror checks ancestors for conflicts in `native_git.rs`; `ref_publication.rs` checks only the target.
- Saved formats to cover in the record: store marker 1/4/5/6, `projection.json` 1/2, pool link and pool marker, overlay state, mirror state and map, mirror pack pin, signed and guarded ref records, publication receipts.

</code_context>

<specifics>
## Specific Ideas

- "git behavior" is the user's standing answer for conflict, rename and protection questions.
- Run the four cases before writing the rules that depend on them.
- Repeat the five upstream merge cases from `.planning/research/SUMMARY.md` on `SliceBackend`.

</specifics>

<deferred>
## Deferred Ideas

None. Discussion stayed within phase scope.

</deferred>
