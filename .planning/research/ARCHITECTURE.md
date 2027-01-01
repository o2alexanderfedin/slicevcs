# Architecture Research

**Domain:** local merge and recovery in a Jujutsu subcommand host (milestone v0.4.0: #6, #4, #11, #10, #65)
**Researched:** 2027-01-01
**Confidence:** HIGH for what the code refuses (read in source). MEDIUM for runtime behavior of sequences (nothing was built or run).

**Path key:** `src/` = `crates/slicevcs-cli/src/`. `jj:` = the pinned Jujutsu 0.48.0 checkout (commit `7c41378`). Note: at this pin `backend.rs`, `merged_tree.rs`, `conflicts.rs` and `tree_merge.rs` are in `jj:core/src/`, and the working-copy traits are in `jj:working-copy/src/`.

**Tags:** **[V]** = verified in source. **[R]** = inferred from source, needs a run.

## Headline findings

1. Storage needs no change for conflicts or merge commits. A conflict is `root_tree: Merge<TreeId>` on the commit; each term is an ordinary tree. The simple backend stores all terms and labels (`jj:simple-stores/src/simple_backend.rs:359-369`). **[V]** No store format bump is needed.
2. Jujutsu already has merge (`new A B`), `rebase`, `duplicate`, `revert`, `resolve`, `undo`, `op restore`. The work is mostly qualification and guards, not new algorithms. No test in `tests/` runs rebase, undo, revert, resolve, duplicate, abandon or `op restore`. Only `tests/git_native_mirror.sh:92-104` makes a merge commit, with no conflict. **[V]**
3. Upstream merge does not meet three #11 requirements:
   - It line-merges binary files. No binary or size check exists (`jj:core/src/tree_merge.rs:368-461`, `jj:core/src/files.rs:332-341`). **[V]**
   - It merges per path name, so rename/delete and rename/rename can merge with no conflict (`tree_merge.rs:215-230`). **[R]**
   - It reads every conflicting file term fully into memory (`tree_merge.rs:441`). **[V]**
4. A conflicted `@` in a projected workspace fails after the operation is already published. **[V]** path, **[R]** end state.
5. One conflicted commit anywhere in a bookmark's unmapped ancestry blocks the Git mirror permanently, even if a child resolved it (`src/native_git.rs:639-653`, `src/native_git/worker.rs:15-31`). **[V]**
6. A publish-bound pooled overlay becomes unpublishable after **any** later operation, because publish requires the operation head recorded at `overlay-init` (`src/ref_publication.rs:248`, `:141-142`). If the base is also rewritten or abandoned, the staged records cannot be read either (`src/pooled_overlay.rs:86`, `src/pooled_revision.rs:66-89`). No command rebinds the overlay. **[V]** source, **[R]** end to end.
7. In a local-only repository nothing but tags is protected from rewrite (`jj:cli/src/config/revsets.toml:27-49`). **[V]**

## Standard Architecture

### System Overview

```
┌────────────────────────────────────────────────────────────────────────────┐
│ jj CLI commands (new, rebase, duplicate, revert, resolve, undo, op, diff)  │
│ + main.rs: dispatch hook (MODIFIED), SliceVCS subcommands (MODIFIED)       │
├────────────────────────────────────────────────────────────────────────────┤
│ Policy (NEW)          History views              Merge safety (NEW)        │
│ protected heads,      metadata_diff (MODIFIED)   binary guard (jj-core),   │
│ confirmations         rename detection (NEW)     rename-conflict check     │
├────────────────────────────────────────────────────────────────────────────┤
│ Consumers of a commit                                                      │
│ projection + FUSE   ref_publication   pooled_overlay   native_git   export │
│ (MODIFIED)          (unchanged rule)  (MODIFIED)       (policy)     (same) │
├────────────────────────────────────────────────────────────────────────────┤
│ SliceBackend: trees v1/v4/v5/v6, commits (NO FORMAT CHANGE)                │
│ content seam (NEW, for fake-backend tests)                                 │
└────────────────────────────────────────────────────────────────────────────┘
```

### Component Responsibilities

| Component | v0.4.0 change | New or modified |
|-----------|---------------|-----------------|
| Contract ADR `docs/design/storage-vcs-contract.md` | Invariants, refusal matrix, format matrix (#6) | New |
| Backend conformance tests, in-memory content fake | #6 contract tests | New |
| `src/backend.rs` | Content seam for write and range read. Optional `get_copy_records` for exact renames (line 224) | Modified |
| `src/projection.rs:381,444-496`, `src/retention.rs:105-292` | Use the concrete `ChunkStore` directly, outside the seam. Keep them concrete and say so in the ADR; include them only if the fake must cover these reads | Unchanged (scope choice) |
| `src/packed_trees.rs`, `src/gitlink_tree.rs`, `src/store_format.rs` | None. Add contract tests only | Unchanged |
| Rename detection module | Exact-content renames, used by diff, path history and merge check | New |
| `src/metadata_diff.rs`, `src/main.rs` `DiffRevisions` | Conflicted trees, renames, staged-overlay comparison | Modified |
| Binary merge guard | Patch in `jj:core/src/tree_merge.rs` (see Pattern 2) | New |
| `src/projection.rs` | State v3: check out a conflicted `@`, refuse reads and staging | Modified |
| `src/projection_fuse.rs` | Refuse a conflicted root with a clear error. No identity change in the small form | Modified (small) |
| `src/pooled_overlay.rs` | Read access and recovery for a hidden base | Modified |
| Protected-head config and confirmation hook in `src/main.rs` | #10 | New |
| `src/native_git*` | Decide and document conflicted-ancestor and rewrite rules; fix force-add loss | Modified |
| `src/ref_publication.rs`, `src/retention.rs` | None expected. `retention.rs:174-197` already walks all conflict terms and predecessors | Unchanged |
| `scripts/release/package.py` | Fail on a missing notice (#65) | Modified |

## Recommended Project Structure

```
docs/design/storage-vcs-contract.md    # NEW: ADR
crates/slicevcs-cli/src/
├── contract_tests.rs (or contract/)   # NEW: cfg(test), in the binary crate
├── renames.rs                         # NEW
├── protect.rs                         # NEW: protected heads and confirmation
└── (existing files, modified as above)
tests/merge_matrix.sh, rewrite_recovery.sh, projected_conflict.sh   # NEW
.github/workflows/contract.yml         # NEW
```

### Structure Rationale

- **Tests in the binary crate:** `src/lib.rs` exports only `authorization`, `signed_refs`, `guarded_refs`. Backend, projection and mirror modules are private to the binary, so external `tests/*.rs` cannot reach them. **[V]**
- **New workflow:** the only Rust CI job is `native-git-mirror.yml`, with path filters. New modules would not trigger it. **[V]**

## Architectural Patterns

### Pattern 1: Pin today's behavior first, then change it

**What:** #6 writes one test per cell of the refusal matrix below, including the gaps. Later phases change a test on purpose.
**When to use:** before any #4, #11 or #10 code.
**Trade-offs:** some tests assert behavior that will be removed. That makes each change visible in review.

### Pattern 2: Put the merge safety rule inside the shared merge path

**What:** `rebase`, `new`, `squash` and `revert` all reach `MergedTree::merge` (`jj:lib/src/rewrite.rs:261-262`, `jj:cli/src/commands/revert.rs:155-166`). A guard in a SliceVCS-only `merge` command would not cover them. `Backend` gets no hook that knows a read is for a merge, and `MergeOptions` has only `hunk_level` and `same_change` (`files.rs:281-286`). **[V]**
**Recommendation:** carry a small binary guard (NUL byte in any term means conflict) in `try_resolve_file_conflict`, and offer it upstream.
**Trade-offs:** `scripts/bootstrap.sh:99-101` verifies a clean checkout at the pinned revision, so this needs a fork commit and a new pin. This is a user decision; record it in the ADR. The alternative is to document that binaries can be line-merged, which conflicts with the #11 text and the project core value.

### Pattern 3: Compute renames on read, never store them

**What:** copy storage is unsupported (`simple_backend.rs:256`), copy records are empty (`simple_backend.rs:343-350`), and the mirror and retention refuse real copy IDs (`native_git.rs:571`, `gitignore.rs:155`, `retention.rs:220`). **[V]**
**What to do:** match removed and added entries by equal `FileId`. This reads no file payloads. Implementing `SliceBackend::get_copy_records` this way should make upstream `status` and `diff` show renames; its consumers are display code only (`jj:cli/src/diff_util.rs:710`). **[V]** consumers, **[R]** output.
**Trade-offs:** rename-plus-edit is reported as delete and add. Similarity matching needs payload reads; leave it for later.

### Pattern 4: Refuse before publishing, or accept and represent

A `WorkingCopy` cannot veto an operation: `check_out` runs after the transaction commits (`jj:cli/src/cli_util.rs:2043-2052`). **[V]** So a projected workspace must accept a conflicted tree. Recommended smallest form:

- Store all terms and labels in `projection.json` v3, so `check_out` and `finish` succeed.
- Refuse all projected reads, mounts and staging until the commit is resolved, with a message that says so.
- Resolve with `jj resolve`, or from a normal on-disk workspace.

Serving the clean paths of a conflicted tree is a larger change. The read side keys on one tree ID: `Projection::value` builds `MergedTree::resolved` from it (`projection.rs:438-443`), as do the FUSE `Node` (`projection_fuse.rs:17`), `generation` (`projection.rs:402`), `active_root` and the staging check. The "conflicted entry" branches (`projection.rs:441`, `:161-168`) cannot fire today. Defer this unless a requirement asks for it.

## Data Flow

### Trace: merge or rewrite commit through each layer

```
jj new/rebase → jj_core merge_trees
    → read_tree per term      SliceBackend (backend.rs:204)
    → file merge              read_file + write_file (backend.rs:174-197)
    → write_tree per term     backend.rs:213 → simple | gitlink | packed
    → write_commit            backend.rs:223 → all parents, all root terms
    → publish operation       cli_util.rs:2043
    → working copy check_out  cli_util.rs:2052
        on-disk workspace (default for init-slice): conflict markers   [R]
        projected workspace: refused (projection.rs:313)               [V]
```

`init-slice` uses the default on-disk working copy (`src/main.rs:156`). Only `project-add` creates projected workspaces. **[V]**

**Tree formats.** Neither simple nor packed trees ever hold a conflict entry. Packed (v4, v6) has a hard cap of 1,000,000 trees with no GC (`src/packed_trees.rs:11,117`). Merge and rebase add trees permanently. **[V]**

**Projection, conflicted `@`.** `check_out` fails, `finish` never runs, and `projection.json` keeps the old tree and operation. The next command finds the workspace stale (`jj:lib/src/workspace.rs:723`). `workspace update-stale` calls `check_out` again (`cli_util.rs:3478`), which refuses again. A mount keeps serving the old tree. A likely escape is to move `@` with `--ignore-working-copy`, or to resolve the commit from another workspace, then `update-stale`. **[R]**

**Projection, staged overlay.** Any snapshotting command (also `status`, `diff`, `undo`) folds the overlay into `@` (`projection.rs:323-330`). **[V]** So "staged but not committed" is visible only through `project-overlay-status`, which prints two tree IDs. #4 needs a non-snapshot diff of baseline against overlay. If `@` was rewritten elsewhere, `update-stale` snapshots the overlay before checkout, so the data should survive, possibly as a divergent change. **[R]**

**FUSE staging.** The generation is one tree ID plus an operation ID (`projection.rs:402`, `projection_fuse.rs:17`). A projection cannot hold a conflicted tree today, so the conflicted-path checks in staging (`projection.rs:161-168`) are unreachable.

**Ref publication.** `publish-ref` allows only fast-forward (`src/ref_publication.rs:181-187`), refuses a conflicted target tree (`:188-192`), a conflicted bookmark (`:89`) and multiple operation heads (`:75`). It checks the target only, not ancestors. **[V]** Native `bookmark set --allow-backwards`, rebase, abandon, undo and `op restore` move bookmarks without going through it.

**Pooled overlay.** Init refuses a conflicted base (`pooled_revision.rs:82-83`). Publish writes exactly one parent (`ref_publication.rs:323`). `overlay-init --bookmark` records the current operation (`pooled_overlay.rs:56-61`). Publish passes it as `expected_operation` (`ref_publication.rs:248`), and `check_expected` refuses any other current operation (`:141-142`, called at `:260` and `:336`). So every later operation (merge, rebase, undo, snapshot, an unrelated bookmark move) makes the stage unpublishable, and no command rebinds it. The records stay readable while the base is reachable. A rewrite or abandon of the base also blocks `overlay-read`, `put` and `delete`, because `open` requires reachability from visible heads. The records stay on disk. Hiding abandoned commits from pooled views is documented (`docs/design/trusted-local-pool.md:52-60`); the effect on staged data is not. Recovery should work through `op restore` or by making the old commit visible again. **[R]**

**Git mirror.** Multi-parent commits convert with ordered parents (`native_git.rs:638-649`). **[V]** Three cases fail:

| Case | What happens | Evidence |
|------|--------------|----------|
| Conflicted commit in unmapped ancestry | Permanent failure | `native_git.rs:653` **[V]** |
| Rewritten or backward bookmark (rebase, amend, undo) | "would need a rewrite"; new destination required | `native_git.rs:724-729`, `worker.rs:298-301`, `remote.rs:688` **[V]** |
| Force-added ignored file, then the commit is rewritten | File is left out of the projection with no error | receipts keyed by commit ID, `native_git.rs:468-515`, `gitignore.rs:89-116` **[V]** logic, **[R]** end to end |

The third case matters most: any amend or rebase before `sync` drops the force-add intent. Native data is not lost. Keying intents by change ID would fix it but changes the policy schema.

**Export.** `export-git` covers imported history only and refuses native-only heads or refs (`git_import.rs:435,451`). Any local merge or rebase of new work triggers that refusal. This is existing, intended behavior. **[V]**

### Refusal matrix (seed for the ADR)

| State | Accepts | Refuses | Gap |
|-------|---------|---------|-----|
| Conflicted root tree | Backend, retention, on-disk workspace **[R]** | Projection `projection.rs:112,313`; mount-revision `main.rs:501`; diff-revisions `main.rs:467`; publish-ref `ref_publication.rs:191`; overlay init `pooled_revision.rs:83`; force-add `native_git.rs:485`; pin-read `:928`; mirror `:653` | Projection refuses after publish |
| Conflicted ancestor, resolved head | publish-ref, mounts, diff | Mirror (permanent) | Rules disagree between publish-ref and mirror |
| Multi-parent commit | All layers read so far; mirror tested | Mirror: virtual root mixed with real parents `native_git.rs:641` | Overlay publish cannot create one |
| Rewritten or hidden commit | mount-revision (index lookup), retention | Pooled mount and overlay open `pooled_revision.rs:89` | Staged records unreadable |
| Any later operation, bound overlay | overlay read and put while the base is reachable | overlay publish `ref_publication.rs:141-142` | No rebind command |
| Non-fast-forward bookmark | Native jj commands | publish-ref, mirror sync, worker, remote | No protected-head rule |
| Conflicted bookmark | Observe reports `blocked` | publish-ref, `mirror sync` `native_git.rs:699` | none |
| Multiple operation heads | Next ordinary jj command merges them **[R]** | publish-ref, mirror, diff, mounts, export | none |
| Read-only pooled front | reads | all writes `backend.rs:135` | none |
| Ordinary command during pooled mount | none | busy (exclusive lease) **[R]** for merge and rebase | Document |
| GC, operation abandon | none | `backend.rs:227`, `main.rs:586-604` | Keep. This is what makes undo safe |

## What the #6 contract must cover

### Already written

- `docs/architecture.md`: identity separation, storage schema table, no implicit migration, process and failure scenarios, trust boundaries.
- `docs/design/`: per-feature contracts for format fences (`packed-tree-metadata`, `trusted-local-pool`), staging state (`writable-projection-staging`), ref rules (`conditional-ref-publication`), mirror refusals (`native-git-mirror`, `local-mirror-worker`, `scoped-git-remote-transport`), GC (`history-retention-inventory`), diff (`immutable-metadata-diff`).
- Tests: `tests/format_guard.sh` (missing and unknown marker refused, store unchanged), unit tests in `store_format.rs`, `packed_trees.rs`, `gitlink_tree.rs`, `backend.rs:233-266`.

### Missing

No ADR, no single invariant list, no refusal or migration matrix, no contract for conflicts or rewrites, no fake backend.

### ADR content

1. **Invariants:** committed objects are immutable; content is synced before its ID is returned; unknown formats are never opened or changed; no GC or operation pruning; conflicts are stored, never auto-published; derived projections never rewrite a ref.
2. **Semantics:** revision identity, change ID, workspace and overlay states, dirty state, history, merge rules, recovery, what push and access mean today (nothing).
3. **Refusal matrix:** the table above.
4. **Decisions:** binary merge guard; rename conflicts; conflicted `@` in projection; protected-head definition; mirror rule for conflicted ancestors; force-add identity.
5. **Engine API surface and gaps:** the table below. State the format-11 constraint: SliceFS format-11 stores are not interchangeable with the native repository format (`docs/architecture.md`).
6. **Durability limit:** jj metadata files are `sync_data`'d (`jj:local-util/src/file_util.rs:334-340`), but directory syncs are explicit only on staging and overlay paths (`backend.rs:65-80`). Make no power-loss claim for merge or rebase in v1/v5. **[V]**

### SliceFS API surface in use **[V]**

| API | Where | Purpose |
|-----|-------|---------|
| `ChunkStore::open`, `Options` | `backend.rs:53,87`, `pool.rs:99` | Writable store |
| `ChunkStore::read_only_dir`, `Options::scratch` | `backend.rs:101,124`, `projection.rs:481` | Pooled, pinned and refreshed readers |
| `ChunkStore::sync` | `backend.rs:54,195` | Durability before an ID is returned |
| `content::Stream` (`push`, `finish`) | `backend.rs:185-192` | File write |
| `content::Reader` (`open`, `len`, `read`), `ObjectKey` | `backend.rs:154,179`, `projection.rs:451,491,496` | Range read |
| `chunk_store::Error::Missing` | `projection.rs:461` | Typed fallback to a fresh reader |
| `chunk_store::file` (`FileReader::open`, `for_each_entry`, `for_each_file_object`) | `retention.rs:249,252,292` | Inventory verification |

### Contract tests and the fake backend

`projection`, `ref_publication`, `retention` and `main` downcast to `SliceBackend`, so a replacement jj `Backend` would be refused there. **[V]** Use two levels:

- A narrow content seam inside `SliceBackend` (stream to key, open range reader, sync), with an in-memory fake. This tests adapter order and failure cases, including sync failure.
- One conformance suite over `dyn jj_lib::backend::Backend`, run on v1, v4, v5, v6. Cover multi-parent and multi-term commits, trees with every value kind, reopen, and read-only refusal. jj's `lib/testutils/src/test_backend.rs:123` can serve as a reference model. **[R]** whether it fits as a dev-dependency.

### Format and migration matrix

| State | Version today | v0.4.0 bump? | Rule |
|-------|---------------|--------------|------|
| Store marker `slicevcs-format` | 1, 4, 5, 6 (`store_format.rs:6-9,71`) | No | Unknown marker refused. Older binaries open stores with conflicted commits and refuse per command |
| Packed arena | V2 magic (`packed_trees.rs:8-9`) | No | Same |
| `projection.json` | 1, 2 (`projection.rs:54`) | 3 only if conflicted trees are accepted | Older binary refuses v3. Rollback: resolve, then write v2 |
| `overlay.json` | 1 (`pooled_overlay.rs:26`) | No, if recovery reuses the fields | Refuse other versions |
| Mirror policy and map | schema 1, `deny_unknown_fields` | Only if force-add identity changes | Older binary refuses new fields |
| Publication receipt | `v1` attribute (`ref_publication.rs:14`) | No | Not created by upstream commands |

## Scaling Considerations

| Scale | Architecture Adjustments |
|-------|--------------------------|
| Small text repositories | None |
| Large binaries in merges | Each term is read whole. The binary guard should stop after a bounded prefix, before the full read |
| Long rebases | Backend concurrency is 1 (`backend.rs:172`); each merged file does a chunk sync (`:195`). Measure before changing |
| Many history rewrites | Packed tree cap of 1,000,000; no GC. Report usage; keep the hard refusal |

### Scaling Priorities

1. **First bottleneck:** memory on large conflicting files.
2. **Second bottleneck:** sync cost on long rebases.

## Anti-Patterns

### Anti-Pattern 1: A SliceVCS command that duplicates jj merge or rebase

**What people do:** add `slicevcs merge` with its own rules.
**Why it's wrong:** upstream commands and automatic descendant rebase bypass it.
**Do this instead:** qualify upstream commands; put safety rules in the shared merge path or the dispatch hook.

### Anti-Pattern 2: Treating `publish-ref` as branch protection

**What people do:** assume fast-forward publication protects a branch.
**Why it's wrong:** every native jj command bypasses it.
**Do this instead:** set `immutable_heads()` through `add_extra_config` (`jj:cli/src/cli_util.rs:4467`). It is a default layer, so user config and `--ignore-immutable` override it. Document it as a safety guard, not security. Undo and `op restore` need a separate rule in the hook.

### Anti-Pattern 3: Storing conflict or rename data in a new tree format

**What people do:** add entry kinds to the tree codecs.
**Why it's wrong:** it changes tree IDs and forces a store migration for data jj already keeps on the commit.
**Do this instead:** keep trees plain.

## Integration Points

### External Services

| Service | Integration Pattern | Notes |
|---------|---------------------|-------|
| Pinned Jujutsu | Path dependencies, clean-pin check | A binary guard needs a new pin |
| Pinned SliceFS | `content`, `ChunkStore` | No change needed |
| Local Git (mirror) | Subprocess | No force push. Keep it that way |

### Internal Boundaries

| Boundary | Communication | Notes |
|----------|---------------|-------|
| jj transaction ↔ `Projected` | `LockedWorkingCopy` (`jj:working-copy/src/working_copy.rs:102`) | Runs after publish |
| CLI ↔ jj commands | `add_dispatch_hook` (`src/main.rs:615`) | Confirmation and recovery guards go here. Today it matches only `util gc` and `op abandon` |
| `renames` ↔ diff, history, merge check, `get_copy_records` | Function call | One implementation |
| Mirror ↔ native history | Read-only pinned backend | Policy decision, no format change |

## Suggested build order

### Dependencies outside the milestone

`docs/roadmap.md:36-45` makes #4 depend on #2 and #6, #11 on #2, #4 and #15, and #10 on #11 and #15. #2 and #15 are open and not in v0.4.0.

| Issue | Already met by existing code | Not met | v0.4.0 treatment |
|-------|------------------------------|---------|------------------|
| #2 commit DAG and ancestry | Ordered parents in `SliceBackend`; ancestry and merge base from the jj index; cycle refusal in the mirror converter (`native_git.rs` `convert`, line 618 on) and hash checks in retention **[V]** | Fixtures for criss-cross bases, missing or malformed parent, cycles, unknown version; measured RAM and query counts | Not a code blocker. Pull the merge-base and bad-parent fixtures into Phase 1 and 3 tests. Leave measurement and compact metadata storage to #2 |
| #15 publication and protected branches | Local compare-and-set, stale rejection, retry receipt, overlay publish **[V]** | Protected branches, verified actors, remote publication, power-loss safety | Enough for #11 "retry on stale destination". #10 "prohibited rewrite of protected head" needs part of the open work |

`protect.rs` overlaps #15 "protected branches". Recommendation: pull in only a local protected-head guard (configured names, refusal of rewrite and backward moves, confirmation). Defer verified actors, mediated enforcement and remote rules; #15 stays open. This is a scope decision for the user.

### Phases

**#65 (independent, any time).** Issue #65 reports no license text for three MIT crates (`ratatui-termina` 0.1.0, `vtparse` 0.6.2, `wezterm-input-types` 0.1.0). `package.py` copies only files the crate ships, so the texts need a **new** checked-in notices directory that the script reads, plus the failure rule. Their absence from the crate sources was not checked here. `package.py:66-90` records `notices: []` without failing. It only looks in each crate's own directory, so jj and SliceFS workspace crates may also have none, although their licenses are copied separately (`:91-97`). The failure rule needs an explicit exception for those. **[R]**

**Phase 1: #6 contract.** ADR, content seam, conformance suite, tests that pin current refusals, CI job. Take the six decisions here, because the binary guard changes the pin and the projection choice changes a state version.

**Phase 2: #4 status, diff, history.** Rename module first. Then diff over conflicted trees, overlay-versus-baseline diff without a snapshot, `get_copy_records`, path history (start from `jj log PATH`; add rename following). Needed before #11 for rename conflicts.

**Phase 3: #11 merge.** In this order:
1. Binary guard. Every later rebase and revert depends on it.
2. Projected workspace with a conflicted `@`, small form (state v3, check out, refuse). `jj new A B` triggers it, so it cannot wait for #10.
3. Rename/delete and rename/rename detection. Decide how it surfaces for upstream commands (warning or recorded conflict). This needs its own research.
4. Merge matrix fixtures in all four formats, including base selection with several ancestors.
5. Mirror behavior for conflicted ancestors, with a clear status message.

**Phase 4: #10 rewrite and recovery.** Qualify `rebase`, `duplicate`, `revert`, `undo`, `op restore`, abort and interruption. Then protected heads and confirmations, overlay recovery, force-add survival, and the documented mirror reconfigure step.

**Before planning phases 3 and 4,** run a short spike on the Linux runner to turn these **[R]** items into facts: conflicted `@` in a projection; stranded overlay; rename/rename merge; a binary line-merge; undo after `publish-ref` with a mirror configured.

## Sources

- SliceVCS source, tests, `docs/architecture.md`, `docs/design/*.md` at `cfc5884`. All 21 design docs were scanned by keyword; only parts were read in full.
- Pinned Jujutsu 0.48.0 source.
- `docs/roadmap.md:30-75`; GitHub issues #2, #4, #6, #10, #11, #15, #65 (read only).
- No web sources; no build or test run.

---
*Architecture research for: local merge and recovery*
*Researched: 2027-01-01*
