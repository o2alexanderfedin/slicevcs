# Phase 2: Status and diff - Research

**Researched:** 2027-01-01
**Domain:** Jujutsu 0.48.0 display path, SliceVCS backend and projected working copy, Git exact-rename rules
**Confidence:** MEDIUM. Source facts were read. Git behavior was run. Nothing in SliceVCS or Jujutsu was built or run, so every new design below is unproven until a hosted run.

<user_constraints>
## User Constraints (from CONTEXT.md)

### Locked Decisions

#### Renames
- Match Git for files that share the same content: pair files with the same file name first, then the rest in path order. Each removed file is used once; leftovers stay added or removed. Empty files are never paired. The result is always the same for the same two trees — **Reversibility:** costly — Phase 3 merge uses the same rule (user, 2027-01-01).

#### Script format
- `diff-revisions` prints only a new format, `slicevcs-metadata-diff-v2`. A rename is one record with the old and the new path. v1 is removed, with no option to get it back — **Reversibility:** costly — scripts read it (user, 2027-01-01).

#### Staged edits in a projected workspace
- `status` and `diff` show staged edits and leave them staged: no snapshot, no new operation, no change to the overlay. The user chose this over a new `project-diff` command, knowing that it differs from Jujutsu elsewhere and needs a larger patch to it — **Reversibility:** costly — it changes what two everyday commands do (user, 2027-01-01).

#### Moved out
- The permissions warning (PERM-01) moved to Phase 2.1, where the full metadata is saved and restored.

#### Decided autonomously
- [Renames] Q: "Where does rename detection live?" → Selected: "One function over two trees, used by `SliceBackend::get_copy_records`, `diff-revisions` and later by merge" — private code
- [Renames] Q: "Is rename data stored?" → Selected: "No. It is computed on read from content IDs; no copy IDs are written, because the mirror and the retention inventory refuse them" — nothing saved
- [Renames] Q: "Does a rename with a changed executable bit count?" → Selected: "Yes, as in Git: equal content is enough, and the record also shows the mode change" — follows the Git rule
- [Script format] Q: "How does v2 order its records and handle `--max-changes`?" → Selected: "Path order of the new path; collect all changes before printing, and fail without any change records when the limit is passed, because a partial list can show a rename as an add" — decided with the new format, before anyone uses it
- [Staged edits] Q: "Which other commands stop saving staged edits?" → Selected: "None. Every other command saves them as today" — keeps the user's choice narrow
- [Staged edits] Q: "Do ordinary workspaces change?" → Selected: "No" — same reason
- [Path history] Q: "Is a new command needed?" → Selected: "No, if `log` with a path already gives the right commits on SliceVCS stores; test and document it" — smallest change
- [Measurement] Q: "How are content reads proved?" → Selected: "Count reads at the content interface in the real command, and replace the constant `file_payload_reads:0` with the measured number" — test and report code

### Claude's Discretion
CONTEXT.md has no discretion section.

### Specific Ideas (from CONTEXT.md)
- "git behavior" is the user's standing answer for conflict, rename and protection questions.
- Git itself (`git diff -M100%`) on the same trees is a good independent result for the change types and renames.

### Deferred Ideas (OUT OF SCOPE)
- Full file metadata: Phase 2.1.
- Renames with changed content (DIFF-F2), history that follows renames (DIFF-F1, #101), pagination (DIFF-F3).
</user_constraints>

<phase_requirements>
## Phase Requirements

| ID | Description | Research Support |
|----|-------------|------------------|
| DIFF-01 | A file renamed without content change is a rename in `status`, `diff` and `diff-revisions` | Pairing rule; `get_copy_records` design; merge-commit hazard |
| DIFF-02 | Added, removed, modified, type and executable-bit changes are correct for text, binary and symlink files, checked against an independent result | Git oracle; flags; jj prints `M` for type and mode changes in summaries |
| DIFF-03 | Compare staged changes in a projected workspace without changing or consuming them | Jujutsu patch design (preview without publication) |
| DIFF-04 | Same versioned machine-readable output for the same two revisions | v2 record design |
| DIFF-05 | List the commits that changed a given path | `log <path>` already does it; test and document |
| DIFF-06 | Measured proof that equal trees cost no content reads, also very wide and very deep | Process counter, report line, fixture sizes |
</phase_requirements>

## Summary

Renames are mostly a backend change. The Jujutsu CLI shows a rename from `CopyRecord.source` and `CopyRecord.target` alone; values come from the trees. `SliceBackend::get_copy_records` can therefore return computed records and `status`, `diff`, `log -p`, `log --summary`, `show` and the template `diff` keyword start to show renames. Two traps need care. Records collected from several parents can make Jujutsu **hide a deletion**. Git's real pairing order is not the order written in CONTEXT.md.

Staged edits need a Jujutsu patch. The smallest design that meets "no snapshot, no new operation, no change to the overlay" is: for a writable projection, `status` and `diff` take the working-copy lock, run Jujutsu's own stale check, read the staged root, drop the lock without `finish`, and render with that tree. No transaction is started. The staged tree has no commit ID, so its copy records must come from a tree-to-tree call, not from `get_copy_records`.

`log <path>` and `files(path)` already compare trees through the backend, including merges. DIFF-05 needs tests and text only. DIFF-06 needs a real counter, because the present `FILE_READ_TRACE` hook exists only in test builds.

**Primary recommendation:** Build in this order: one rename module (walker plus pure pairing), then v2 and `get_copy_records`, then the Jujutsu patch with a new pin, then the history and measurement tests.

## Project Constraints (from CLAUDE.md)

From `AGENTS.md`, `CONTRIBUTING.md` and the user's global rule:

- GitFlow. Work on a scoped branch from `develop`; the pull request goes to `develop`. No direct commits, force pushes or deletion of protected branches.
- Do not bypass the GitFlow route check or product verification gates.
- No credentials, internal infrastructure logs or employer data in the repository.
- Heavy builds and tests run on an approved isolated runner (GitHub-hosted Ubuntu 24.04; public logs, synthetic data only). No builds on the development Mac.
- "Avoid doing things with little to no value."

## Architectural Responsibility Map

| Capability | Primary Tier | Secondary Tier | Rationale |
|------------|-------------|----------------|-----------|
| Rename pairing | SliceVCS library code (new `renames.rs`) | — | One function for backend, `diff-revisions`, later merge |
| Rename display in `status`/`diff`/`log` | `SliceBackend::get_copy_records` | Jujutsu renderer (unchanged) | The renderer already reads copy records |
| Machine format | `metadata_diff.rs` + `main.rs` | — | SliceVCS-only command |
| Staged view | Patched Jujutsu CLI and working-copy trait | `projection.rs` | Snapshot policy is decided inside `cli_util.rs` |
| Path history | Jujutsu revset engine (unchanged) | backend `read_tree` | Already works |
| Content-read count | `SliceBackend::read_file` | dispatch hook in `main.rs` | Single content-read point of these commands |

## Standard Stack

No new crate and no version change. Use `jj-lib`, `jj-core`, `jj-cli` 0.48.0 (base `7c41378f`, patched) and the pinned SliceFS. [VERIFIED: `scripts/bootstrap.sh:47-50`]

```bash
jj_base_pin=7c41378fabc3603d72c4b77fc3ab77cc0aab1412
jj_patch_tree=62c00ee1432232e4474be5016029d5e112c6e74e
jj_pin=68d933c3a5c0ebaa6472ac73f23831ad6964f27b
slicefs_pin=b09850e4621a3a94cf9fba5961dbd458a0e74359
```

Test tools: `git` (oracle), Python standard library, `cargo test`.

## Package Legitimacy Audit

Not applicable. The phase installs no external package. Removed: none. Flagged: none.

## Q1: Copy records

All Jujutsu citations are the unpatched base `7c41378f`. The existing patch moves `cli_util.rs` lines after 786 by two or more.

### Who calls `get_copy_records`, and with what

| Consumer | Call | Source |
|----------|------|--------|
| `status` | once per parent: `(parent.id, @.id)`; records are accumulated | `cli/src/commands/status.rs:96-102` |
| `diff --from/--to` | `(from.id, to.id)` | `cli/src/commands/diff.rs:138` |
| `diff -r` | every parent of the roots times every head | `cli/src/commands/diff.rs:168-175` |
| `log -p`, `log --summary`, `show` | `show_patch`, once per parent | `cli/src/diff_util.rs:655-670` |
| template `diff` keyword | once per parent | `cli/src/commit_templater.rs` `TreeDiff::from_commit` (about line 1870) |
| `debug copy-detection` | once per parent | `cli/src/commands/debug/copy_detection.rs:46` |

The CLI always passes `paths = None` and then filters records by `record.target` (`cli/src/diff_util.rs:710-721`). The backend receives commit IDs only.

No copy records (they pass an empty set or never ask): `absorb` (`lib/src/absorb.rs:119`), `interdiff` (`interdiff.rs:139`), evolog inter-diff (`diff_util.rs:635`, `commit_templater.rs:1069`), built-in diff editor (`merge_tools/builtin.rs:607`). A tree-wide grep for `get_copy_records|CopyRecords|CopyRecord` found no use in annotate, resolve, rebase, merge or revsets. No SliceVCS mirror or export file calls it. **So returning records is display-only and changes no saved data.** [VERIFIED: grep of the pinned source]

### Can the renderer show a rename from `CopyRecord` alone?

Yes. `copies_tree_diff_stream` uses `source` and `target`; `resolve_copy_source` reads the source value from the rendered "before" tree and calls it a rename when the source is absent or a folder in the "after" tree (`core/src/copies.rs:174-244`). A grep found no reader of `source_file`, `source_commit` or `target_commit` outside construction. [VERIFIED: grep of the pinned source]

Consequences:
- Symlink renames work. Put the symlink ID bytes into `source_file` (`FileId::from_bytes`, as `backend.rs:242` does). The Git backend skips symlinks only because of that field type (`git-backend/src/git_backend.rs:1500-1505`). Rendering of a symlink rename is **unverified by a run**.
- `status` and `diff --summary` print `R {old => new}`; `--git` prints `rename from` / `rename to`; `--name-only` and `--types` show the new path only.

### Hazard: a deletion can disappear

`CopyRecords::add_records` marks a target with two different sources as unusable but keeps both source keys (`core/src/copies.rs:68-93`). The diff stream then drops a deletion when `has_source` is true and the deleted path is no target (`copies.rs:182-189`). Result: the target shows as a plain add and **both deletions are not shown**. A deletion can also vanish when the record's target is not part of the rendered diff. Both happen only when records come from commit pairs that do not match the rendered "before" tree: merge commits, and `diff -r` with several heads or roots. The git backend has the same upstream behavior. Read in code, not run.

**Rule for `get_copy_records(root, head)`:**
1. If `root`, `head` or, for a merge, any parent of `head` has an unresolved root tree, return nothing.
2. If `head` has two or more parents and `root` is one of them: pair only paths that are removed against **every** parent with the same value, and added against every parent. Return this same set for each parent. Jujutsu drops exact duplicate records (`copies.rs:74-81`), and the set matches the auto-merged parent tree that is rendered.
3. Otherwise pair `root` tree against `head` tree.
4. If a walker limit is passed (depth, tree reads, entries), return nothing, not an error. An error would break `status` on a repository that works today.

**In the patched `diff -r`:** ask for records only when there is one head and either one "from" parent or the parents are exactly that head's parents. Otherwise use no records (add and remove, nothing hidden). This also covers ordinary workspaces, so it is a deliberate tiny change there; keep it inside the SliceVCS patch.

Known limits to document: conflicted commits show add and remove; `diff --from <parent> --to <merge>` shows a rename that came from the other parent as add and remove.

### Implementation notes for the backend

- `get_copy_records` is synchronous and returns a stream. Return `stream::once(async { ... }).try_flatten().boxed()`; do not call `block_on`.
- The stream must be `Send`. The present recursive `walk` holds `&mut dyn Write`. Refactor it into a collector with an explicit stack over `&dyn Backend` (`read_tree`), used by both the backend and `diff-revisions` (`store.backend()`).
- A removed leaf is: before is a file or symlink, after is absent **or a folder**. An added leaf is the mirror case. A file/symlink change at one path is a type change, not a rename source.

## Q3: The pairing rule

### What Git does

[CITED: diffcore-rename.c at tag v2.50.1, `find_identical_files` and `find_exact_renames`, confidence LOW per the classify seam; behavior confirmed by local runs with git 2.50.1 (Apple Git-155)]

Git walks the **added** files in path order. Each takes, among unused removed files with the same blob, the first with the same base name, else the first in path order. Non-regular files must have equal modes. It looks at no more than 100 candidates. `renameLimit` does not apply to exact renames.

| Case (scratch repository, `git diff -M100% --raw`) | Git result |
|---|---|
| removed `p/name`; added `a/other`, `z/name` (same bytes) | `p/name -> a/other`, `z/name` added |
| removed `s/a`, `s/b`; added `t/b`, `t/c` | `s/b -> t/b`, `s/a -> t/c` |
| empty file moved, default options | paired (`R100`) |
| empty file moved, `--no-rename-empty` | delete and add |
| symlink and regular file with the same blob | not paired |
| symlink moved | paired |
| moved and made executable | paired, modes differ |
| `f` becomes a symlink, old bytes appear in `g` | `T f`, `A g` |
| `f` becomes folder `f/` holding the same bytes | `f -> f/inner` |
| source kept (copy), or source modified | no rename |
| 121 identical removed files, only the last has the new file's name | first file paired; the name match is missed (100 cap) |
| removed `a.txt`, `a/b` | `a.txt` sorts before `a/b` (plain byte order) |

Git's merge engine sets `rename_empty = 0` (`merge-ort.c:3351`, tag v2.50.1), so "no empty files" matches Git merge, not `git diff`. The oracle must pass `--no-rename-empty`.

### Rule that matches the locked wording

> Replaced on 2027-01-01 by Option A: one pass over the added files in path order, same file name preferred. Use the rest of this section, but not "Pass 1" and "Pass 2".

- Candidates: removed and added leaves of kind file or symlink. Key = (kind, content ID). The executable bit is ignored. Gitlinks and folders never pair.
- Files with empty content never pair.
- "Path order" = byte order of the full internal path string. This is Git's order. It is **not** `RepoPath`'s `Ord`, which sorts `/` before every byte (`core/src/repo_path.rs:545-570`).
- Pass 1: for each added leaf in path order, take the first unused removed leaf with the same key and the same final name.
- Pass 2: for each added leaf still unpaired, in path order, take the first unused removed leaf with the same key.
- The rest stay added or removed. No candidate cap.

The rule uses only paths and IDs, so it is deterministic. Group with `(key, name)` and `key` maps of queues; do not compare every pair.

It differs from Git in two places: row 1 of the table (the locked wording gives `p/name -> z/name`), and the 100-candidate cap (do not copy it). See "Decisions for the user".

### Empty content ID without a read or a write

Opening each candidate to ask its length would count as a content read. Add `empty_key()` to the private `Content` trait. The fake computes it from its store. For SliceFS, compute it once with `ChunkStore::hash_only(Options{scratch, ..Default::default()}, Keep::Nothing)` plus `content::Stream::default().finish(..)` (`chunk-store/src/engine.rs:435`, `slicefs/src/content.rs:387-408`). **Unverified.** Add a `content_contract` assertion that `empty_key()` equals the ID of a written empty file, on the fake and formats 1, 4, 5, 6. If it fails for `hash_only`, fall back to writing one empty file into a temporary store in scratch, opened with the same options as the repository store, and use that ID (no content read, no repository write; also unverified). Do not open each candidate to ask its length: that breaks the zero-read result.

## Q2: Staged edits in a writable projection

### Why the snapshot happens

`workspace_helper_with_stats` (`cli_util.rs:480`) snapshots when `is_working_copy_writable` (`:834`). `snapshot_working_copy` (`:1828`) locks the working copy, runs `handle_stale_working_copy` (`:3435`), calls `LockedWorkingCopy::snapshot` (`:1856`), and on a changed tree commits a transaction (`:1927`). `Projected`'s `snapshot` returns the overlay root in memory only; the state file changes only in `finish`.

### Options

| Option | Verdict |
|--------|---------|
| SliceVCS dispatch hook | Cannot work. The hook gets `&CommandHelper` and can only call or skip the inner dispatch (`cli_util.rs:4537-4548`). It cannot change snapshot policy. |
| Own `status`/`diff` subcommands that replace the built-ins | `cmd_status`, `cmd_diff` and their argument structs are `pub(crate)`, so this copies both files into SliceVCS and drifts. How clap treats a second subcommand named `status` is not verified. |
| Patch: run the snapshot with `integrate_operation = false` (what `--no-integrate-operation` does) | About 15 lines and every `@` use works. **Rejected:** it writes a commit, view, **operation** and index on each run (`lib/src/transaction.rs:149-187`), and `@` shows a commit ID that is never published. This breaks "no snapshot, no new operation". |
| **Patch: preview without a transaction** | **Recommended.** Writes nothing. |

Today `slicevcs status --no-integrate-operation` should already keep the overlay (read in code, not run). Do not present that as the feature.

### Recommended patch

Extend `patches/jj-native-ignore.patch` (it already changes `working_copy.rs`), then repin.

| File | Change |
|------|--------|
| `working-copy/src/working_copy.rs` | `WorkingCopy::keeps_staged_edits() -> bool` (default false); `WorkingCopy::tree_copy_records(from, to)` (default empty); `LockedWorkingCopy::staged_tree() -> Option<&MergedTree>` (default none) |
| `cli/src/cli_util.rs` | New `CommandHelper::workspace_helper_keeping_staged(ui) -> (helper, stats, Option<MergedTree>)`. Split `load_from_workspace` so it can take an already loaded operation |
| `cli/src/commands/status.rs` | `cmd_status` calls the new helper; `tree` = staged tree if present; copy records from `tree_copy_records(parent_tree, staged)`; one hint line saying the staged edits are not in `@` yet |
| `cli/src/commands/diff.rs` | `cmd_diff` calls the new helper; substitute the staged tree for `@`; records as in the table below; the multi-head/root records rule from Q1 |

Estimated size: about 120 to 150 added lines in four files [ASSUMED].

The new helper:
1. If the working copy does not keep staged edits, or `is_working_copy_writable()` is false (`--at-op`, `--ignore-working-copy`), call `workspace_helper_with_stats` unchanged.
2. Read the operation heads. If there is not exactly one, fail and tell the user to run `log --ignore-working-copy` once. The normal loader would merge them and **write an operation** (`cli_util.rs:853-885`). The host commands already refuse this way (`main.rs:492-493`).
3. Load the repository at that head.
4. `start_working_copy_mutation()` (takes `projection.lock` and reloads `projection.json`), then `handle_stale_working_copy`, then clone `staged_tree()`, then **drop without `finish`**.
5. Build the helper with `may_snapshot_working_copy = false`.

Decide the branch by working-copy **type**, not by "has an overlay now". Otherwise an edit staged between load and lock would be consumed by the normal snapshot path. The types are [VERIFIED: `projection.rs:27-28`]:

```rust
pub const NAME: &str = "slice-projected-readonly-v1";
pub const WRITABLE_NAME: &str = "slice-projected-writable-v1";
```

Only the writable one returns true.

### `diff` forms and `@`

| Form | With staged edits |
|------|-------------------|
| `diff`, `diff -r @`, any `-r` whose only head is `@` | "after" tree = staged |
| `diff --from X` (to defaults to `@`), `diff --to @` | "after" = staged |
| `diff --to X` (from defaults to `@`), `diff --from @` | "before" = staged |
| `-r` with several heads that include `@` | fail with a clear message; do not silently show committed content |
| `-r` that does not have `@` as a head (`@-`, a child of `@`) | unchanged, committed content |
| `st`, user aliases | same code path (`st = ["status"]`, `cli/src/config/misc.toml:9`) |
| `diff -T`, `--tool`, `--git`, `--stat` | follow the two trees, so they see staged content |

Copy records: if either side was replaced, call `tree_copy_records(from_tree, to_tree)` and filter by the matcher; else the normal call.

**`@` elsewhere does not change.** The "Working copy (@)" line, user templates, `files()` and other revsets describe the committed `@`, which can read `(empty)` while changes are listed. That is why `status` needs the hint line.

### Staleness, concurrency, what the user sees

- `projection.json` is replaced atomically and holds operation, baseline and overlay together, so one read is consistent [VERIFIED: `projection.rs:70-78`, `// One atomic replacement for root, operation, and workspace name.` ... `file.persist(state_path.join(STATE))`].
- The lock is exclusive and blocking [VERIFIED: `projection.rs:132-134`, `.open(self.state_path.join("projection.lock"))` then `lock.lock().map_err(wc_err)?;`]. `status` during `project-write` waits, then shows the new state. A write after `status` drops the lock is not shown. No partial state is possible.
- Stale or sibling operation: `handle_stale_working_copy` gives the same errors as today. **No auto-update**, even with `snapshot.auto-update-stale`, because recovery snapshots the overlay into a divergent commit (see the contract).
- An unexpected file in the control directory still fails (`lock_mutation` calls `ensure_control_only`).
- **New visible behavior:** in a writable projection, `status` and `diff` now fail when there are several operation heads, where today they merge them. Test it and document it.
- Read-only projections and on-disk workspaces: no change.
- Every other command (`log`, `show`, `commit`, `new`, plain `slicevcs`) still saves the overlay.

## Q4: `slicevcs-metadata-diff-v2`

### Today [VERIFIED: `metadata_diff.rs:9-10,104-120`]

```rust
const MAX_DEPTH:usize=256;
const MAX_TREE_READS:u64=1_000_000;
...
emit(out,&json!({"record":"change","path":child.as_internal_file_string(),"change":change,
    "before":describe(lv),"after":describe(rv),"content_changed":content_changed(lv,rv),
    "executable_changed":mode_changed,"copy_metadata_changed":copy_metadata_changed}))?;
...
if max_changes==0||max_changes>1_000_000{return Err(err("max-changes must be 1..=1000000"))}
emit(out,&json!({"record":"header","format":"slicevcs-metadata-diff-v1","trusted_local_only":true}))?;
emit(out,&json!({"record":"complete","counts":counts,"file_payload_reads":0}))
```

### Design

- Header, change records, complete record, as now. Only the format string changes, and `file_payload_reads` is measured.
- New `change` value `renamed`, with `old_path` (old) and `path` (new). `content_changed` is false; `executable_changed` is set; `before`/`after` describe both sides. `old_path` appears on renames only.
- Keep the other v1 fields. This is the smallest change.
- Order: byte order of `path` (the old path for removals). When a folder record and a file record have one path, put `removed` first.
- Folder records stay (`added`, `removed`, `type_changed` for folders, as v1 emits them). When a rename consumes the file side of a file/folder type change, emit the folder side as its own `added` or `removed` record. Test `f -> f/inner` and `d/x -> d`.
- Print nothing until the walk and pairing are done. On a passed limit, print no change record and no `complete` record.
- Forward rule, write it in the doc: readers must ignore unknown object keys. Phase 2.1 can then add keys inside `before`/`after` and new `*_changed` booleans.

### Limits and memory

`--max-changes` counts printed records (a rename is one). Stop the walk when collected entries pass twice the limit, which is the most that can still pair down to the limit. Keep the tree-read and depth limits. Memory is O(changes): roughly a few hundred bytes per entry, so a worst case of some hundred MB at the 1,000,000 default [ASSUMED]. Path history of the limit: no pagination (DIFF-F3).

### Who reads v1 today

`crates/slicevcs-cli/src/main.rs` and `metadata_diff.rs` (producer), `tests/metadata_diff.sh`, `docs/design/immutable-metadata-diff.md`, and the marker `^METADATA_DIFF_PASS ` in `scripts/ci/native-ignore-hosted-fixtures.sh`. The mirror and export do not read it. `docs/architecture.md` and `docs/roadmap.md` mention it only by name. [VERIFIED: repository grep]

## Q5: Path history

`log <paths>` with no `-r` starts from `all()` and adds `RevsetFilterPredicate::File` (`cli/src/commands/log.rs:142-160`). The engine uses `has_diff_from_parent` (`default-index/src/revset_engine.rs:1363-1372, 1426-1458`): it compares the commit tree with the merged parent tree through the store, so SliceVCS trees are read by `SliceBackend::read_tree`. Nothing is missing in code (read, not run).

Behavior to test and document:
- A commit is listed when the path differs from the **auto-merged parents**. A merge that only joins is not listed; a merge with a manual change is. A merge commit that is conflicted only because of the auto-merge is not listed.
- A commit rebased into a conflict on the path is listed.
- A rename is not followed: the old path lists its history up to and including the removal; the new path starts at the rename commit. With `-p` or `--summary`, `log <new path>` shows that commit as `R`.
- Empty commits are not listed. `log <path>` snapshots the working copy (and saves a staged overlay), as every other command does.
- On a conflicted parent state, the filter can read file content to resolve it. This is not part of DIFF-06.

## Q6: Measuring content reads

- `FILE_READ_TRACE` is `#[cfg(test)]` [VERIFIED: `backend.rs:224`], so the real binary has no counter.
- Add a process-wide `AtomicU64` incremented in `SliceBackend::read_file` where it calls `self.content.reader` (`backend.rs:228`). For `status`, `diff` and `diff-revisions` this is the only content-read path. `Projection::reader/range/file_len` bypass `Content` but none of these commands use them.
- `diff-revisions`: print it as `file_payload_reads`.
- `status`/`diff`: when `SLICEVCS_REPORT_CONTENT_READS=1`, the dispatch hook prints `slicevcs: content_reads=N` to stderr after the command (name is a proposal). Nothing else changes.
- Always include a **positive control**: `diff --git` of a modified file must report N > 0. Without it, a dead counter passes.

### Cases

| Case | Expected |
|------|----------|
| `diff-revisions A A`, and two commits with the same tree | `tree_reads` 0, reads 0 |
| A to B, one unrelated root file changed, huge wide and deep folders equal | reads 0, small `tree_reads`, both folders counted as skipped |
| A to B with one change inside the wide folder and at the bottom of the deep chain | reads 0 (metadata only); `entries_compared` about the width |
| `status` clean; `diff --from B --to C` (equal trees) | reads 0 |
| `diff --summary` and `status` with only renames | reads 0 |
| `diff --git` on a modified file | reads > 0 |

### Sizes

Start with 10,000 files in one folder (identical bytes) and 200 nested folders, both overridable by environment variables. Depth stays below `MAX_DEPTH = 256` and path limits. Every file write calls `chunks.sync()` (`SliceWriter::finish`), so build time grows with the file count; **calibrate in the first hosted run** and raise only if cheap. The hosted fixture wrapper allows 600 s per fixture. Standard public `ubuntu-24.04` runners have 4 CPU, 16 GB RAM, 14 GB SSD [CITED: docs.github.com/en/actions/reference/runners/github-hosted-runners, confidence LOW per the classify seam]. Packed stores cap tree records at 1,000,000 [VERIFIED: `packed_trees.rs:10`, `const MAX_RECORDS:u64=1_000_000;`]. No Jujutsu tree-depth limit was found by grep; deep-tree recursion in a debug build is unverified.

## Q7: Tests and docs that must change

| File | Why | Hosted workflow that runs it |
|------|-----|------------------------------|
| `tests/metadata_diff.sh` | expects v1 and rename as add plus remove | `native-ignore.yml` (PR to `develop`), `release-qualification.yml` (PR to `main`) |
| `tests/writable_projection.sh:118-124` | asserts `status` empties the overlay | same two |
| `tests/contract_interrupted_rebase.sh:49` | `setup_projection` uses `status` to save `c.txt`, then asserts it with `files_of @`, which passes `--ignore-working-copy` [VERIFIED: `tests/lib/contract.sh:97`, `"$BIN" file list --ignore-working-copy -r "$1"`]. **Will fail.** Use `log -r @` instead | `contract-linux.yml` |
| `tests/contract_expected.txt` | should not change, because the stale check is reused; verify in the hosted run | `contract-linux.yml` |
| `docs/design/writable-projection-staging.md` (workflow, lines 38-42, qualification text) | says `status` saves staged edits | none |
| `docs/design/immutable-metadata-diff.md` | describes v1; keep the old measured table as history | none |
| `docs/design/storage-and-vcs-contract.md` | add the staged-view rule under Workspace; "Phase 2 adds a warning" for permissions is stale (moved to 2.1) | none |
| `scripts/bootstrap.sh`, `docs/build.md`, `.github/workflows/native-ignore.yml` (lines 65-66, 124-125), `release-qualification.yml` (same pin lines) | new patch tree and commit | all builds |

Unchanged on purpose: `tests/projection_smoke.sh` (read-only projection), `tests/product_integration.sh` (`status` then `commit`; `commit` still saves).

`rust-tests.yml` and `contract-linux.yml` do not list `patches/**`; the pin change in `bootstrap.sh` triggers them. New shell fixtures run only if added to `mounted()` in `scripts/ci/native-ignore-hosted-fixtures.sh`.

**Repin without a build:** in a disposable clone of the base commit, `git apply --index --binary` the new patch, `git write-tree`, then `git commit-tree` with the fixed author, date and message that `scripts/bootstrap.sh` uses. `tests/bootstrap.sh` substitutes its own fixture pins and needs no edit.

## Architecture Patterns

### Data flow

```
status / diff (writable projection)
  load workspace -> single op head? --no--> refuse
        | yes
  lock projection -> stale check -> read staged root -> unlock (no finish)
        |
  before tree / staged tree --> tree_copy_records --+
                                                    v
status / diff / log -p / show (other)          renames::walk + renames::pair
  commit ids -> get_copy_records -------------------^        ^
                                                             |
diff-revisions: one op head -> two commit trees -> walk + pair -> v2 JSONL
                                                             |
                                          Phase 3 merge (later, same pair)
```

### Components

```
crates/slicevcs-cli/src/
  renames.rs        # new: collector over &dyn Backend, pure pair(), unit tests
  metadata_diff.rs  # v2 printer over the collector
  backend.rs        # get_copy_records, empty_key, read counter
  projection.rs     # three trait methods
  main.rs           # read-count report in the hook
```

### Anti-patterns

- Returning a changed tree from `read_commit` for the real `@` ID to avoid the patch: content no longer matches its ID.
- Storing copy IDs: the mirror (`native_git.rs:571`) and retention inventory refuse them.
- Using `tree.diff()` order or `RepoPath` order for pairing.
- Calling the blocking lock for `overlay_roots()` and then a second lock for the tree: two reads, two states. Use one locked object.

## Code Examples

Skeletons only. **None of this was compiled.**

### Copy records from an async tree walk (`backend.rs`)

```rust
fn get_copy_records(&self, p: Option<&[RepoPathBuf]>, root: &CommitId, head: &CommitId)
    -> BackendResult<BoxStream<'_, BackendResult<CopyRecord>>> {
    let (paths, root, head) = (p.map(<[_]>::to_vec), root.clone(), head.clone());
    Ok(stream::once(async move {
        let records = self.rename_records(paths, &root, &head).await?; // Q1 rules
        Ok::<_, BackendError>(stream::iter(records.into_iter().map(Ok)))
    })
    .try_flatten()
    .boxed())
}
```

### Pairing, old wording, replaced by Option A (`renames.rs`)

```rust
// removed, added: slices of (path, Key) sorted by path bytes; Key = (kind, id).
// Empty-content files are filtered out before this call.
let mut used = vec![false; removed.len()];
let mut from: Vec<Option<usize>> = vec![None; added.len()];
for same_name in [true, false] {
    for (a, (path, key)) in added.iter().enumerate() {
        if from[a].is_some() { continue; }
        // real code: queues keyed by (key, name) and by key, not a scan
        let hit = removed.iter().enumerate().find(|(r, (old, k))| {
            !used[*r] && k == key && (!same_name || file_name(old) == file_name(path))
        });
        if let Some((r, _)) = hit { used[r] = true; from[a] = Some(r); }
    }
}
// Decision 1, option A (Git): one pass over `added`; same name first, else any.
```

### Staged view (`projection.rs`)

```rust
fn keeps_staged_edits(&self) -> bool { self.writable }                    // impl WorkingCopy
fn staged_tree(&self) -> Option<&MergedTree> { self.wc.overlay.as_ref() }  // impl LockedWorkingCopy
```

## Don't Hand-Roll

| Problem | Do not build | Use instead |
|---------|--------------|-------------|
| Rename rendering | own `status`/`diff` printer | `CopyRecord` + Jujutsu renderer |
| Stale-workspace detection | own comparison of state and head | `handle_stale_working_copy` |
| Path history | new command | `log <path>`, `files()` |
| Expected results | hand-written tables only | the same fixture in a Git repository |

## Common Pitfalls

1. **Hidden deletion** with accumulated records (Q1). Test: merge commit whose parents hold the same bytes under different names; assert every removed path is printed.
2. **`status` consumes the overlay** through a path that still snapshots (alias, `--no-integrate-operation`, TOCTOU). Test: hash `projection.json`, `op_heads`, `op_store`, `store/commits`, `store/trees` (or packed files) and `index` before and after `status`, `st`, and each `diff` form; all equal. Warm the repository once first, and exclude lock files.
3. **Op-head merge writes an operation** without any snapshot. Test two heads: refuse, heads unchanged.
4. **Path order**: `a.txt` against `a/b`.
5. **Empty files** paired by accident; also the oracle must use `--no-rename-empty`.
6. **Contract script breakage** (`setup_projection`, Q7).
7. **Pins** in five places; the hosted jobs compare them literally.
8. **Status letters.** Jujutsu summaries print `M` for a type change and for a mode change (`diff_util.rs`, `DiffEntryStatus` has no type value). The oracle must map Git `T` to `M` for `status`; `diff` and `diff-revisions` show the detail.
9. **Extra tree reads**: `log -p` and `diff` now walk trees twice (records, then render). Accept; equal trees still cost nothing.

## Runtime State Inventory

Not a rename or migration phase. No saved format changes: v2 is command output, records are computed on read, and `projection.json` is unchanged.

## State of the Art

| Old | New |
|-----|-----|
| `diff-revisions` v1, rename as add plus remove | v2, one `renamed` record; v1 removed |
| `status` in a writable projection saves staged edits | `status` and `diff` only show them |
| `file_payload_reads:0` constant | measured |

## Assumptions Log

| # | Claim | Section | Risk if Wrong |
|---|-------|---------|---------------|
| A1 | The patch is about 120-150 added lines in four Jujutsu files | Q2 | Planning size only |
| A2 | `hash_only` gives the same content ID as a writer front | Q3 | Empty files pair; the contract assertion catches it; fallback in Q3 |
| A3 | v2 memory is some hundred MB at the default limit | Q4 | Lower the default or stream to disk |
| A4 | 10,000 wide and 200 deep fit the runner and the 600 s limit | Q6 | Adjust sizes after calibration |
| A5 | Dropping the lock without `finish` has no side effect in `Projected` (read in code; trait contract for other types not relied on) | Q2 | Overlay change; Pitfall 2 test catches it |

Not verified by any run: every new SliceVCS and Jujutsu behavior, symlink rename rendering, the `--no-integrate-operation` remark.

## Open Questions (RESOLVED)

RESOLVED on 2027-01-01: both recommendations are accepted.
1. `status` shows `M` for type and executable-bit changes. Recommendation: keep Jujutsu's letters; no patch.
2. Conflicted commits and some merge comparisons show add and remove instead of rename. Recommendation: accept and document; Phase 3 calls the pairing on resolved base and side trees.

## Decisions for the user

**Resolved on 2027-01-01: Option A** (Git's real order). See the corrected decision in 02-CONTEXT.md. Ignore the two-pass rule and sketch above.

**1. Pairing order.** The locked decision says "Match Git" and then describes an order that is not Git's. With removed `p/name` and added `a/other`, `z/name`, Git pairs `a/other`; the written rule pairs `z/name`.
- Option A: Git's real order (one pass over added files in path order; same name preferred). The `git diff` oracle then agrees everywhere except more than 100 identical files.
- Option B: the written two passes. Same-name moves always win; the oracle needs an exception.
- **Recommendation: A**, because the standing answer is "git behavior". Ask before planning the rename module, since Phase 3 reuses it. Without an answer, the locked wording (B) applies. Only the pairing loop differs.

## Environment Availability

| Dependency | Required By | Available | Version | Fallback |
|------------|------------|-----------|---------|----------|
| git (local) | oracle design, repin | yes | 2.50.1 | — |
| Rust build, FUSE (local) | nothing allowed locally | not to be used | — | GitHub-hosted Ubuntu 24.04 |
| GitHub-hosted `ubuntu-24.04` | all builds, FUSE, measurement | per workflows | Rust 1.100.0 pin in repo [ASSUMED from milestone research] | none |

Blocking: none.

## Validation Architecture

### Test Framework
| Property | Value |
|----------|-------|
| Framework | Rust `cargo test`; Bash fixtures with `BIN`, `WORKROOT`, a `PASS` line |
| Config file | `Cargo.toml`; no separate test config |
| Quick run command | `cargo test --locked -p slicevcs` (hosted only) |
| Full suite command | `bash scripts/bootstrap.sh --test`, then `contract-linux.yml` and `native-ignore.yml` on the pull request |

Local checks allowed: `bash -n` on scripts, `git apply --check` of the patch on a clone of the base.

### Phase Requirements to Test Map
| Req ID | Behavior | Test Type | Command | File Exists? |
|--------|----------|-----------|---------|--------------|
| DIFF-01 | pairing rule: names, order, empty, mode, symlink, file/folder, >100 candidates | unit | `cargo test --locked -p slicevcs renames` | no, Wave 0 (`renames.rs`) |
| DIFF-01 | merge commit with equal bytes hides no removal; renames in `status`, `diff`, `log --summary`, `show` | unit + e2e | `bash tests/metadata_diff.sh` | extend |
| DIFF-02 | v2 records equal a Git repository built by the same mutations (`git diff -M100% --no-rename-empty --raw -z`), folder records filtered | e2e | `bash tests/metadata_diff.sh` | extend |
| DIFF-03 | staged edits in `status`, `st`, every `diff` form; nothing changes; `commit` still saves; concurrent `project-write`; stale and two-head refusals | e2e, FUSE | `PACKED_TREES=0/1 REQUIRE_FUSE=1 bash tests/writable_projection.sh` | extend |
| DIFF-04 | repeated and fresh-process output is byte-equal; limit prints no change record; unchanged op heads | e2e | `bash tests/metadata_diff.sh` | extend |
| DIFF-05 | `log <path>` and `files()` lists for edit, rename, merge, conflict, rebase | e2e | new `tests/path_history.sh` | no, Wave 0 |
| DIFF-06 | Q6 table including positive control | e2e | new `tests/diff_reads.sh` (or a section of `metadata_diff.sh`) | no, Wave 0 |

### Sampling Rate
- Per task commit: `bash -n` locally; no local build.
- Per wave: push and read hosted `rust-tests`, `contract-linux`, `native-ignore`. Use one plan per wave: they share one branch and a new push cancels older runs.
- Phase gate: all hosted checks green.

### Wave 0 Gaps
- [ ] `renames.rs` unit tests
- [ ] `tests/path_history.sh` and read-count fixture, plus `check` lines and markers in `native-ignore-hosted-fixtures.sh`
- [ ] Git repository builder beside the fixture in `metadata_diff.sh`
- [ ] Update `contract_interrupted_rebase.sh` before the first patched run

## Security Domain

ASVS level 1. The tool is a trusted-local CLI; `diff-revisions` already states `trusted_local_only`.

| ASVS Category | Applies | Standard Control |
|---------------|---------|------------------|
| V2 Authentication | no | — |
| V3 Session Management | no | — |
| V4 Access Control | no | no new access path; ACLs are out of scope |
| V5 Input Validation | yes | full indexed commit IDs only (existing); `serde_json` escaping for paths; bounded depth, reads, entries |
| V6 Cryptography | no | content IDs come from SliceFS; no new hashing code |

| Threat | STRIDE | Mitigation |
|--------|--------|-----------|
| Large tree exhausts memory or time | DoS | walker limits; backend returns no records past a limit |
| A removal hidden from review | Tampering (of what the user sees) | Q1 rules and Pitfall 1 test |
| Read command changes history or staged data | Tampering | no transaction, no `finish`, hash-before-and-after test |
| Race between `status` and writers | Tampering | one locked object, atomic state file |
| File names with terminal control bytes | Spoofing | upstream Jujutsu behavior, not changed here; escaping not verified |
| Data in public CI logs | Information disclosure | synthetic fixtures only; the read report prints a number only |

## Sources

### Primary
- Jujutsu source at `7c41378f`: `cli_util.rs`, `commands/status.rs`, `commands/diff.rs`, `commands/log.rs`, `diff_util.rs`, `commit_templater.rs`, `core/src/copies.rs`, `repo_path.rs`, `backend.rs`, `lib/src/transaction.rs`, `lib/src/workspace.rs`, `default-index/src/revset_engine.rs`
- Pinned SliceFS: `content.rs`, `chunk-store` `engine.rs`, `file.rs`, `hash_only.rs`
- Repository: `backend.rs`, `metadata_diff.rs`, `main.rs`, `projection.rs`, tests, workflows, design documents
- Local `git` 2.50.1 runs in disposable repositories

### Secondary and tertiary
- [git diffcore-rename.c v2.50.1](https://raw.githubusercontent.com/git/git/v2.50.1/diffcore-rename.c), [merge-ort.c v2.50.1](https://raw.githubusercontent.com/git/git/v2.50.1/merge-ort.c)
- [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

## Metadata

- Standard stack: HIGH, no change.
- Architecture: MEDIUM, source read, not built.
- Pitfalls: MEDIUM; the hidden-deletion cases are from reading code.
- Valid until: the Jujutsu or SliceFS pin changes.
