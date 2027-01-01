# Feature Research

**Domain:** Local merge and recovery in a version control system (milestone v0.4.0: #4, #6, #10, #11, #65)
**Researched:** 2027-01-01
**Confidence:** HIGH for what the source code contains. LOW to MEDIUM for runtime behaviour: nothing was built or run.

## How to read this

- `J/` = pinned Jujutsu 0.48.0 source (`7c41378f`). `S/` = `crates/slicevcs-cli/src/`.
- **BUILT**: SliceVCS code exists and a SliceVCS test covers it (the test was not run here).
- **JJ?**: the embedded jj has it in source. No SliceVCS test covers it. **Unverified, needs a test run.**
- **PARTLY**, **MISSING**: as written.
- Class: **TS** table stakes, **DF** differentiator, **AF** do not build. Complexity: **L**, **M**, **H**.

jj commands exercised by SliceVCS shell tests today: `commit`, `log`, `file show`, `file track`, `edit`, `status`, `new` (including two-parent merges, `tests/git_mirror_source.sh:162`), `bookmark create/set/delete`, `config set`, and the refusals of `util gc` and `op abandon` (`tests/retention_inventory.sh:61`). A word search of `tests/*.sh` finds no run of jj `rebase`, `duplicate`, `revert`, `resolve`, `restore`, `abandon`, `undo`, `redo`, `diff`, `file annotate` or `file search`.

## Main findings

1. **Rename awareness is missing.** The metadata store returns no copy records (`J/simple-stores/src/simple_backend.rs:343`), and `SliceBackend` delegates to it (`S/backend.rs:224-226`). `jj diff` and `jj status` exist, but will show a rename as delete plus add.
2. **Merge can resolve silently where users expect a conflict** (read from source, not run):
   - File merge has no binary check. It reads every side fully and merges by line (`J/core/src/tree_merge.rs:368,451`, `J/core/src/files.rs:332`). Two disjoint binary edits may merge into a broken file.
   - Tree merge is path based and ignores copy records. Rename on one side plus delete on the other resolves cleanly with the new path kept. Two different renames keep both. A file added to a renamed directory stays in the old directory.
3. **No real protected head.** jj immutability covers `trunk()`, tags and untracked remote refs (`J/cli/src/config/revsets.toml:45-49`). The SliceVCS lockfile has no `gix` or `jj-git-backend`, so there are no remotes and `trunk()` should fall back to `root()`. Only `publish-ref` enforces fast-forward (`S/ref_publication.rs:185`).
4. **Projected workspaces cannot hold a conflict** (`S/projection.rs:308-313`). Merge resolution needs an ordinary workspace.
5. **Most of #10 and much of #11 already exist in jj.** The work there is tests, a written behaviour contract, and closing the gaps above. Do not write new merge or rebase commands.
6. **Three issue phrases do not fit the jj model** and need rewording in requirements: "staged changes" (jj has no index), "conflicts cannot be committed" (jj commits conflicts by design), "hardlink/ACL change" (the tree model has neither).

## Feature Landscape

### Table Stakes (Users Expect These)

| Feature | Why Expected | Complexity | Notes |
|---------|--------------|------------|-------|
| `status` and `diff` show renames | Git and jj users see `R old -> new` | M | Exact-content detection in `SliceBackend::get_copy_records`. Changes no stored data |
| Path history | `git log -- path`, `jj log path` | L | Exists. Add tests. Follow renames later |
| Clean three-way merge, explicit text conflict | Core VCS behaviour | L | Exists in jj. Add oracle tests |
| Binary conflict, never a line merge | Git refuses to text-merge binaries | M-H | Gap. Needs a change in jj core or a guard. Decision needed |
| Rename/delete and rename/rename are visible | Git reports both as conflicts | M-H | Gap. Minimum: document and warn |
| Undo of any local operation | `jj undo`, Git reflog plus `reset` | L | Exists in jj. Add tests |
| Abort and interruption leave a usable repo | `git merge --abort` | M | jj has no in-progress state. Needs kill tests |
| No deletion of untracked work | `git checkout` refuses to overwrite | L | Exists in jj. Add tests |
| Protected ref cannot be moved back or rewritten by accident | Branch protection habit | M | Gap |
| Unknown store format is refused untouched | Core Value | L | Built |
| Written contract with contract tests | #6 | M | Missing |
| Every package ships all license texts | Legal duty | L | Three crates missing |

### Differentiators (Competitive Advantage)

| Feature | Value Proposition | Complexity | Notes |
|---------|-------------------|------------|-------|
| Metadata-only diff that reads no file content | Cheap on large binary trees | Built | Extend with exact renames and staged trees |
| Conflicts stored in commits | No `--continue` state; resolve later (`J/docs/conflicts.md:24-27`) | Free | Keep jj behaviour |
| Publish gate: expected operation and head | Stale writers lose; conflicted trees are refused | Built | `S/ref_publication.rs:139,185,191` |
| Operation counts in machine output | Proves "cost follows changed paths" | L | Partly built (`S/metadata_diff.rs:120`) |
| Exact rename detection by content ID | Free of content reads, deterministic, no threshold | M | Better fit than Git's similarity score for binaries |

### Anti-Features (Commonly Requested, Often Problematic)

| Feature | Why Requested | Why Problematic | Alternative |
|---------|---------------|-----------------|-------------|
| Git-like index or staging area | "staged changes" in #4 | Conflicts with the jj working-copy commit | Report `@` against parents; report projection stage against its baseline |
| `--continue` / `--abort` state machine | Git habit | jj operations are atomic | Document `jj undo` |
| SliceVCS-own `merge`, `rebase`, `revert` commands | Familiar names | Second semantics to keep in sync | Map: merge = `jj new A B`, cherry-pick = `jj duplicate -o`, revert = `jj revert`, reset = `jj edit` / `restore` / `bookmark set` |
| Similarity-based rename detection | Git parity | Reads content; threshold makes results unstable | Exact content ID only |
| Versioned ACL, xattr, ownership, hardlink identity | #4 and #11 list them | New tree format, migration, out of scope | Document as not represented; test what happens |
| Binary or custom merge drivers | #11 "optional" | Runs external code, breaks determinism | Conflict, then `jj resolve --tool :ours` / `:theirs` |
| Prompts on every rewrite | #10 "confirmation" | Rewrites are undoable; breaks scripts | Require an explicit flag only for protected refs and unrecoverable actions |
| Chunk or range statistics in diff | #4 "optional" | Can leak object existence | Defer until access control exists |

## Gap Table: one row per acceptance item

### #4 Status, diff, path history

| ID | Item | Status | jj source | SliceVCS code / test | Class, Cx |
|----|------|--------|-----------|----------------------|-----------|
| 4.1 | Truth oracle for identical trees | BUILT (metadata), not an independent byte oracle | - | `S/metadata_diff.rs:55`; `tests/metadata_diff.sh:52` | TS, L |
| 4.2 | Rename | **MISSING** | Display support: `J/core/src/copies.rs:174`; no records from store `simple_backend.rs:343` | add plus remove, `tests/metadata_diff.sh:23`; `docs/design/immutable-metadata-diff.md` | TS, M |
| 4.3 | Add / delete | BUILT | `J/cli/src/commands/diff.rs:198` | `S/metadata_diff.rs:97`; `tests/metadata_diff.sh` | TS, L |
| 4.4 | Partial binary edit | PARTLY: reports "changed", no range or size data | `jj diff` prints a binary marker, `J/cli/src/diff_util.rs:1991-1995` | `tests/metadata_diff.sh:20,34` | TS, L |
| 4.5 | Text edit, text patch vs binary | Change flag BUILT; patch JJ? | `J/cli/src/commands/diff.rs:53` (`--git`, color-words) | `tests/metadata_diff.sh` (flag only) | TS, L |
| 4.6 | Symlink | BUILT in diff | `J/core/src/backend.rs:412` | `tests/metadata_diff.sh:27` | TS, L |
| 4.7 | Hardlink | **MISSING, by model**: two paths become two files | No hardlink value in `TreeValue`, `J/core/src/backend.rs:399-417`; checkout removes before writing, `local_working_copy.rs:754` | No test. FUSE has no `link` | AF (test and document), L |
| 4.8 | Mode change | BUILT for executable bit only | `J/core/src/backend.rs:406` | `S/metadata_diff.rs:106`; `tests/metadata_diff.sh:30` | TS, L |
| 4.9 | ACL change | **MISSING, by model** | No ACL field in tree | none | AF (document), L |
| 4.10 | Very wide directory | BUILT at 1,024 changed-dir and 4,096 pruned entries | - | `tests/metadata_diff.sh:13-19` | TS, L |
| 4.11 | Deep nesting | PARTLY: limit 256 exists, no deep test | - | `S/metadata_diff.rs:9,58` | TS, L |
| 4.12 | No read of unchanged payloads | BUILT for `diff-revisions`. `jj status`/`diff`: JJ? | jj snapshot rereads only files whose stat changed (needs a run) | `S/metadata_diff.rs:89,120`; `tests/metadata_diff.sh` | TS/DF, L |
| 4.13 | Op counts, wall time, CPU/RSS per changed path | PARTLY: counts built; time and RSS only measured by the test | - | `S/metadata_diff.rs:12-19,120`; `tests/metadata_diff.sh:53` | DF, M |
| 4.14 | Deterministic machine output | BUILT for `diff-revisions`. `status` has no template output | `diff -T`, `J/cli/src/commands/diff.rs:90-107` | `tests/metadata_diff.sh:55` (repeat compare) | TS, L |
| 4.15 | Distinguish working, staged/proposed, committed | PARTLY. `jj status` covers `@`. Projection status gives only two tree IDs; pooled overlay has no status command | `J/cli/src/commands/status.rs:96-112` | `S/main.rs:390-399`; `tests/product_integration.sh:36` | TS, M |
| 4.16 | Path history | JJ? No rename following | `J/cli/src/commands/log.rs:82-85`; `files()` revset, `J/docs/revsets.md:434` | none | TS, L |
| 4.17 | Blame / search for eligible files | JJ? No rename following | `J/cli/src/commands/file/annotate.rs:39`, `search.rs:44` | none | TS (blame), L |
| 4.18 | Incremental, paginated, stable output | PARTLY: `log -n` limits; no cursor; diff fails at its limit | `log.rs:91-92` | `S/metadata_diff.rs:96`; design doc lists pagination as follow-up | DF, M |
| 4.19 | Optional range/chunk stats without leaks | MISSING | none | none | AF for now |

Note for 4.15: in a projected workspace, a jj snapshot moves the staged overlay into the working tree (`S/projection.rs:323-330`). So `jj status` there may not be read-only. Needs a test.

### #11 Three-way merge

`Ord` = ordinary workspace. `Proj` = projected workspace: any unresolved result cannot be checked out (`S/projection.rs:308-313`). A risk to test: the operation may be recorded before checkout fails, leaving the workspace stale.

| ID | Item | Ord | Proj | Evidence (jj source; SliceVCS) | Class, Cx |
|----|------|-----|------|--------------------------------|-----------|
| 11.1 | Base selection for DAG, criss-cross | JJ? | same | Recursive virtual base `J/core/src/commit.rs:313`; test `J/lib/tests/test_rewrite.rs:80` | TS, L |
| 11.2 | Reuse identical subtrees | JJ? Changed files are read whole, not by chunk | same | Trivial resolve `J/core/src/tree_merge.rs:215`; full read in `:368-451` | TS / DF, L to test, H to chunk-merge (defer) |
| 11.3 | Clean disjoint merge | JJ? (clean two-parent `new` runs in `tests/git_native_mirror.sh:96`, without a content oracle) | JJ? | `tree_merge.rs:368-451` | TS, L |
| 11.4 | Overlapping text conflict | JJ? | No | `J/docs/working-copy.md:31-38` | TS, L |
| 11.5 | Divergent binaries | **PARTLY, risk**: may line-merge silently | same | No binary guard: `tree_merge.rs:451`, `files.rs:332`. Markers may also be written into a conflicted binary | TS, M-H |
| 11.6 | Optional binary merge driver | MISSING | No | `jj resolve` runs a tool after the conflict | AF |
| 11.7 | Rename/delete | **MISSING**: likely resolves with no conflict | same | Path-based `tree_merge.rs`; `resolve_trivial`, `J/core/src/merge.rs:455` | TS, M-H |
| 11.8 | Rename/edit | **MISSING**: edit likely stays as delete/modify conflict at old path; new path keeps old content | No | same | TS, H |
| 11.9 | Rename/rename | **MISSING**: likely both new paths, no conflict | same | same | TS, M-H |
| 11.10 | Delete/modify | JJ? | No | `J/cli/tests/test_resolve_command.rs:885` | TS, L |
| 11.11 | Type collision (file/dir) | JJ? conflict; `jj resolve` refuses it | No | `test_resolve_command.rs:927`; `J/cli/src/merge_tools/mod.rs:111-112` | TS, L |
| 11.12 | Permission conflict | JJ? executable bit only | No | `merge_tools/mod.rs:120,377` | TS, L |
| 11.13 | Hard links | **MISSING, by model** | same | `J/core/src/backend.rs:399-417` | AF (document) |
| 11.14 | Symlinks | JJ? conflict; `jj resolve` refuses it, fix by `restore` or editing | No | `merge_tools/mod.rs:111-112` | TS, L |
| 11.15 | Directory moves | **MISSING**: no directory rename detection | same | path-based merge | AF for detection; document |
| 11.16 | Unicode / raw names | PARTLY: non-UTF-8 names are skipped and reported, never tracked. No normalization | same | `local_working_copy.rs:1778` | TS (document), L |
| 11.17 | Mixed content (one merge with several kinds) | JJ? | No | no test | TS, L |
| 11.18 | Conflicting ACL/policy changes, deny by default | **MISSING, nothing to merge**: no ACL in versioned trees | same | `S/authorization.rs` is not wired into merge | AF for v0.4.0 |
| 11.19 | Keep both sources, structured conflict state | JJ? | No | Commit holds several root trees, `J/simple-stores/src/simple_backend.rs:367`; `J/docs/technical/conflicts.md:17` | TS, L |
| 11.20 | No partial destination ref publish | BUILT for `publish-ref` | same | One operation update under lock, `S/ref_publication.rs:153-`; `tests/ref_publication.sh` | TS, L |
| 11.21 | Unresolved conflicts not committed implicitly | **Conflicts with jj model.** BUILT as a publish gate only | same | Refused by `publish-ref` (`ref_publication.rs:191`), mirror (`S/native_git.rs:653`), mount (`S/main.rs:500`), `diff-revisions` (`:467`). `jj bookmark set` is not gated | TS, M (reword) |
| 11.22 | Conflict cancellation | JJ? `undo` or `abandon`; reverse operations simplify conflicts | `undo` JJ? | `J/cli/src/commands/undo.rs:49`; `J/docs/technical/conflicts.md:59-63` | TS, L |
| 11.23 | Resolve, then atomic publication | PARTLY: both halves exist, no joined test | No | `J/cli/src/commands/resolve.rs:54` (external tools: 2 sides only, `merge_tools/mod.rs:118`) | TS, L |
| 11.24 | Retry on stale destination | BUILT (same request ID retry only while it is the latest operation) | same | `ref_publication.rs:112,139`; `tests/ref_publication.sh:53-93` | TS, L |
| 11.25 | Crash | PARTLY: refuses multiple op heads; no real kill test | same | `ref_publication.rs:75`; `tests/ref_publication.sh:98` | TS, M |
| 11.26 | Deterministic; verify tree hashes, ancestry, source invariance | PARTLY: no oracle tests. Result depends on `merge.same-change` and `merge.hunk-level` | same | `J/docs/config.md:2210-2229`. Compare tree IDs; commit IDs include timestamps | TS, M |

### #10 Rebase, cherry-pick, revert, recovery

| ID | Item | Ord | Proj | Evidence (jj source; SliceVCS) | Class, Cx |
|----|------|-----|------|--------------------------------|-----------|
| 10.1 | Linear rebase | JJ? | JJ? if result is clean | `J/cli/src/commands/rebase.rs:48-`; `J/cli/tests/test_rebase_command.rs` | TS, L |
| 10.2 | Nonlinear rebase | JJ? | JJ? if clean | `test_rebase_command.rs:261,411` | TS, L |
| 10.3 | Cherry-pick with conflict | JJ? `jj duplicate -o` | No | `J/cli/src/commands/duplicate.rs:55`; `J/cli/tests/test_duplicate_command.rs:21` | TS, L |
| 10.4 | Revert binary change | JJ? Line merge risk from 11.5 applies | JJ? if clean | `J/cli/src/commands/revert.rs:50`; `J/cli/tests/test_revert_command.rs:21,366` | TS, L |
| 10.5 | Revert namespace changes | JJ? Renames revert as paths; later edits to renamed files hit 11.7-11.9 | JJ? if clean | same | TS, L |
| 10.6 | Recovery after abort | JJ? `jj undo` | JJ? | `J/docs/conflicts.md:24-27`; `J/cli/src/commands/undo.rs:49` | TS, L |
| 10.7 | Recovery after interruption | PARTLY. jj: `workspace update-stale`. Divergent op heads make `publish-ref` and `diff-revisions` refuse until a jj command merges them | Risk: pending overlay blocks checkout (`S/projection.rs:310`) | `J/docs/working-copy.md:101-124`; `S/main.rs:457`; `docs/design/conditional-ref-publication.md` (add/remove not power-loss atomic) | TS, M |
| 10.8 | Prohibit rewrite of protected head | **PARTLY, weak** | same | `J/cli/src/cli_util.rs:2719`; `revsets.toml:45-49`. No `check_rewritable` in `undo`, `op restore` or bookmark commands; `--ignore-immutable` bypasses. Only `publish-ref` is fast-forward only | TS, M |
| 10.9 | Restore previous local ref | JJ? `undo`, `op restore`, `bookmark set --allow-backwards`. `publish-ref` cannot | JJ? | `J/cli/src/commands/bookmark/set.rs:54`; `J/cli/src/commands/operation/restore.rs:31` | TS, L |
| 10.10 | Undo / ref log (scope) | JJ? `op log`, `op restore`, `op revert`, `undo`, `redo`, `evolog` | JJ? | `J/cli/tests/test_undo_redo_commands.rs:18`. History kept: GC and `op abandon` blocked, `S/main.rs:587-606` | TS, L |
| 10.11 | No untracked work deletion by default | JJ? Checkout skips existing files; `workspace remove` refuses untracked but deletes **ignored** files | Control directory must stay empty, `S/projection.rs:122-128` | `local_working_copy.rs:799,2492`; `J/cli/src/commands/workspace/remove.rs:132-134,218-222` | TS, L |
| 10.12 | Explicit confirmation of destructive operations | **MISSING** for rewrites. Unrecoverable actions are blocked | same | jj prompts only in `converge`, `config`, `git push`; `tests/product_integration.sh:55` | TS (define first), M |
| 10.13 | Old commit IDs immutable; published history never rewritten silently | IDs: JJ? (content addressed). Published: see 10.8 | same | `S/backend.rs:227-230` | TS, M |
| 10.14 | Authored vs committer identity | JJ? author kept, committer reset on rewrite | same | `J/lib/src/commit_builder.rs:252-260` | TS, L |
| 10.15 | Reset and checkout safety | JJ? snapshot before change, so edits are recoverable. Exception: untracked large files (see below) | Refuses with pending overlay | `J/docs/working-copy.md:101-110` | TS, L |
| 10.16 | Deterministic replay order; label later optional operations | Order: JJ? Labels: MISSING | same | `revert.rs` help text (reverse topological order) | TS, L |

### #6 Storage and VCS contract

| ID | Item | Status | Evidence | Class, Cx |
|----|------|--------|----------|-----------|
| 6.1 | ADR with explicit invariants | MISSING (pieces in `docs/architecture.md`, design notes; `:165` defers to #6) | no ADR file | TS, M |
| 6.2 | Define revision identity, workspace, dirty state, refs, commit, history, merge, push/pull, access, durable vs transient | PARTLY: scattered, merge and recovery not written | `docs/architecture.md:42-45`, `docs/prd.md` | TS, M |
| 6.3 | Failure matrix | MISSING | - | TS, M |
| 6.4 | Migration, upgrade, rollback matrix; no bump without plan | PARTLY: refusal built; no migration or rollback document | `S/store_format.rs:6-9,71` (versions 1, 4, 5, 6) | TS, M |
| 6.5 | API surface; SliceFS API inventory and missing primitives | MISSING as a document | used APIs at `S/backend.rs:13-15` | TS, M |
| 6.6 | DI, no globals, test doubles | PARTLY: jj `Backend` trait is the seam; one test-only thread-local; no fake | `S/backend.rs:17-22,165` | TS, M |
| 6.7 | Contract tests with fake backend and pinned SliceFS | **MISSING** | no fake or mock in `S/` | TS, M-H |
| 6.8 | Pinned SliceFS version | BUILT | `scripts/bootstrap.sh:46-47` | TS, L |
| 6.9 | Incompatible store stays unopened and unmodified | BUILT | `S/backend.rs:81-83`; `S/store_format.rs:118`; `tests/format_guard.sh` | TS, L |
| 6.10 | App metadata outside content identity | PARTLY: true in code, not written or tested | file ID is the SliceFS key, `S/backend.rs:183-196`; receipt is operation metadata | TS, L |
| 6.11 | Document native vs Git behaviour | PARTLY | `docs/design/native-git-mirror.md`, `git-import-export.md`, `docs/adoption.md` | TS, L |
| 6.12 | Upstream SliceFS issues only if needed | Process item | - | - |

The marker covers the content store only. The contract should also list the other on-disk formats: tree arena, pool link, projection state, overlay stage, mirror policy and map, ref receipt, signed proposals.

### #65 Builds, packaging, onboarding

Milestone scope is the license notices (`.planning/PROJECT.md`). Other rows are here for completeness.

| ID | Item | Status | Evidence | Class, Cx |
|----|------|--------|----------|-----------|
| 65.1 | One-command build, clean checkout | BUILT (#70) | `scripts/bootstrap.sh`; `tests/bootstrap.sh` | done |
| 65.2 | Pins, no change to existing repos, clear errors, locked builds | BUILT | `bootstrap.sh:44-72` | done |
| 65.3 | Test clean, repeat, mismatched, dirty, no outside writes | BUILT (test script read, not run) | `tests/bootstrap.sh:53-104` | done |
| 65.4 | Evaluate git/vendored deps; one `fuser` | BUILT as a recorded decision | `docs/build.md:79-89` | done |
| 65.5 | License notices in the package | **PARTLY**: none for `ratatui-termina` 0.1.0, `vtparse` 0.6.2, `wezterm-input-types` 0.1.0 | issue comment; `scripts/release/package.py:66-86`. All three come from non-optional jj-cli TUI deps (`ratatui`, `sapling-streampager`), so features cannot remove them | TS, L |
| 65.6 | Packaging fails when a third-party crate has none | **MISSING** | `package.py:83-86` records an empty list | TS, L |
| 65.7 | Validate tarball, checksums, instructions | BUILT per issue comment | `scripts/release/verify-mounted.sh:14`; `package.py` | done |
| 65.8 | Contributor guide, matrix, bug template, public test entry points | BUILT per issue comment | `CONTRIBUTING.md`; `.github/ISSUE_TEMPLATE/` | done |
| 65.9 | No untrusted PRs on private runner | BUILT | `CONTRIBUTING.md:39`; `.github/workflows/` | done |
| 65.10 | Newcomer can try a tagged pre-alpha; proof and limits discoverable | BUILT per issue comment | `docs/adoption.md` | done |

Open rule for 65.6: SliceFS crates (path dependencies) have no license file in their own crate directory. and their manifests set `license` but no `license-file`. By reading the script, their `notices` list would be empty too (not checked against a real package); only the project-level copies cover them (`package.py:90`). A plain "empty notices fails" rule may fail on them. The requirement must say how workspace-level licenses count.

## Expected behaviour (user expectations)

| Case | Git | jj (and SliceVCS today, from source) |
|------|-----|--------------------------------------|
| Rename in diff | Detected by similarity | Depends on backend copy records; SliceVCS gives none |
| Binary changed on both sides | Conflict, keeps one side in the tree | Line merge attempted, no binary check |
| Rename/delete, rename/rename | Conflict | Path-based; likely clean |
| Criss-cross bases | Recursive virtual base (`ort`) | Same idea, recursive |
| Conflict during merge or rebase | Stops; `--continue` / `--abort` | Commits the conflict; resolve later or `undo` |
| Cherry-pick, revert | New commits | `duplicate`, `revert`: new commits |
| Undo | Reflog plus `reset`; uncommitted work can be lost | Operation log; working copy is snapshotted first |
| Protected branch | Server-side rules | Client-side immutable revsets; can be overridden |

Git column: `git-merge` manual of the local Git 2.50.1 for renames, criss-cross and `--abort`; the rest is general Git knowledge, not re-checked.

## Feature Dependencies

```
[#6 contract + oracle test harness]
    └──required by──> [#4 diff/status tests]
                          └──requires──> [exact rename records in SliceBackend]
    └──required by──> [#11 merge tests]
                          └──requires──> [decision: binary and rename merge rules]
                                             └──required by──> [#10 rebase / revert / cherry-pick tests]
[protected-ref definition] ──required by──> [#10 protected head, confirmation]
[#65 notice check]  (independent)

[#10 rebase] ──conflicts──> [Git mirror: a rewritten published head is refused]
[#11 conflicted commits] ──conflicts──> [Git mirror: any conflicted ancestor blocks projection]
```

### Dependency Notes

- **#4 rename records do not fix merge.** jj merge code does not read copy records. Only diff display does.
- **Binary and rename merge rules need a decision early.** The merge code is inside pinned jj core. `SliceBackend` only receives the merged bytes, so it cannot refuse a bad merge there. Options: (a) patch jj or contribute upstream; (b) check at `publish-ref` (catches merge commits, not every rebase); (c) document jj behaviour. Recommendation: (a) for binaries; (c) plus a warning for renames and directory moves.
- **Git mirror (#71):** the mirror refuses a conflicted tree anywhere in the unmapped ancestry (`S/native_git.rs:653`) and never forces a rewritten ref (`:728`; `docs/design/native-git-mirror.md`). Fixing a conflict in a child commit is not enough; the conflicted commit must be rewritten before it is published. Document and test this.
- **Keep copy IDs unchanged.** The mirror refuses non-placeholder copy metadata. Report renames through copy records only; do not write copy IDs.
- **Protected heads are partly config:** `immutable_heads()` is a revset alias (`J/cli/src/config/revsets.toml:48`), so SliceVCS can protect commits from rewrite with a shipped default. Bookmark movement, undo and `op restore` need new gating.
- **Large files:** jj leaves new files over 1 MiB untracked (`J/cli/src/config/misc.toml:60`; `tests/smoke.sh:13` raises it). For a binary-friendly VCS this surprises users: the file is not in history and not protected by undo. Decide a SliceVCS default or state it clearly.

## MVP Definition

### Launch With (v0.4.0)

- [ ] Contract record (ADR) with invariants, failure and migration matrix, and "not represented" list (hardlink, ACL, xattr, ownership, empty directory)
- [ ] Contract test harness with an expected-tree oracle and a fake backend
- [ ] Exact-content rename records, shown by `status`, `diff` and `diff-revisions`
- [ ] Merge, replay and undo test matrix over the jj commands, in ordinary and projected workspaces
- [ ] Binary merge produces a conflict
- [ ] Rename and directory-move merge behaviour documented, with tests that pin it
- [ ] Protected refs that `rebase`, `abandon`, bookmark moves and undo respect, or a clear documented limit
- [ ] Kill tests for interrupted rebase, checkout and publication
- [ ] License notices plus failing check

### Add After Validation (v0.4.x)

- [ ] Rename-aware merge conflicts (rename/delete, rename/rename, rename/edit): when users hit silent results
- [ ] Path history and blame that follow renames
- [ ] Cursor pagination and timing fields for `diff-revisions`
- [ ] Per-path status for projected and pooled stages

### Future Consideration (v2+)

- [ ] Similarity-based renames, directory rename detection
- [ ] Chunk-level merge of large files
- [ ] ACL or policy content in trees (needs #5, #14)
- [ ] Merge drivers

Item #10 asks to label optional work: `converge`, `absorb`, `arrange`, `bisect`, interactive `split`/`diffedit` come with jj but should be stated as unqualified in v0.4.0.

## Feature Prioritization Matrix

| Feature | User Value | Implementation Cost | Priority |
|---------|------------|---------------------|----------|
| Contract and test harness | HIGH | MEDIUM | P1 |
| jj merge/replay/undo tests | HIGH | LOW-MEDIUM | P1 |
| Binary conflict guard | HIGH | MEDIUM-HIGH | P1 |
| Exact rename records | HIGH | MEDIUM | P1 |
| Protected refs | HIGH | MEDIUM | P1 |
| Interruption tests | HIGH | MEDIUM | P1 |
| License notices and check | MEDIUM | LOW | P1 |
| Rename merge conflicts | MEDIUM | HIGH | P2 |
| Pagination, metrics | LOW | MEDIUM | P3 |

## Competitor Feature Analysis

| Feature | Git | Jujutsu | Our Approach |
|---------|-----|---------|--------------|
| Rename tracking | Similarity detection | Backend copy records | Exact content records |
| Conflicts | Index state | Stored in commits | Keep jj; gate publication |
| Binary merge | Conflict | No check in core merge | Must conflict |
| Recovery | Reflog | Operation log | Keep jj; keep pruning disabled |
| Protection | Server rules | Immutable revsets | Local rule, stated as not a security boundary |

## Sources

- SliceVCS source, tests, `docs/prd.md`, `docs/roadmap.md`, design notes (working tree, branch `docs/codebase-map`)
- Jujutsu 0.48.0 pinned source: `cli/src`, `cli/tests`, `lib`, `core`, `simple-stores`, `docs`
- GitHub issues #4, #6, #10, #11, #65 with comments
- Local `git-merge` manual (Git 2.50.1)

---
*Feature research for: SliceVCS v0.4.0 local merge and recovery*
*Researched: 2027-01-01*
