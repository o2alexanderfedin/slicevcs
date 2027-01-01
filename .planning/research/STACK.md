# Stack Research

**Domain:** Local merge and recovery in a Jujutsu subcommand host (milestone v0.4.0: #4, #6, #10, #11, #65)
**Researched:** 2027-01-01
**Confidence:** HIGH for what the pinned source says. Nothing was built or run, so runtime behavior is listed separately.

**Source roots used in citations**

- `jj/` = sibling checkout `../jj`, Jujutsu 0.48.0, commit `7c41378f`. Paths in tables and text without a `sv/`, `slicefs/`, `tests/`, `scripts/` or `docs/` prefix are relative to it.
- `sv/` = `crates/slicevcs-cli/src/`
- `slicefs/` = sibling checkout `../slicefs`, pin `b09850e4`

## Main answer

- **Add no crate and change no version.** jj-lib and jj-cli 0.48.0 already provide diff, conflicts, merge, rebase, duplicate, revert, op log, undo and restore. The `slicevcs` binary registers the default jj commands (`sv/main.rs:614-615`, `jj/cli/src/commands/mod.rs:100`).
- **The main code gap is rename detection.** SliceVCS passes copy records to SimpleBackend, which returns an empty stream.
- **The main risks are behavior, not libraries.** These are the binary merge, unprotected bookmarks, and conflicts in projected workspaces.

## Recommended Stack

### Core Technologies

| Technology | Version | Purpose | Why Recommended |
|------------|---------|---------|-----------------|
| jj-lib, jj-core (path pin) | 0.48.0 | Merge, rewrite, operations, diff | Already linked. Covers #10 and #11 mechanics. |
| jj-cli (path pin, `default-features = false`) | 0.48.0 | User commands | Already exposed. Wrap or guard; do not rewrite. |
| SliceFS (path pin) | 2.9.2, no change | Content IDs | Same bytes give the same `FileId` (`slicefs/crates/slicefs/src/content.rs:414`). This makes exact rename detection free. |
| Rust | 1.100.0, no change | Toolchain | jj requires 1.97.1 or newer (`jj/Cargo.toml:26`). |

### Supporting Libraries

All are already direct dependencies.

| Library | Version | Purpose | When to Use |
|---------|---------|---------|-------------|
| `jj_core::diff::ContentDiff` | 0.48.0 | Line similarity (`jj/core/src/lib.rs:43`, `diff.rs:605`) | Only if the requirements ask for rename-with-edit detection |
| `futures` | =0.3.32 | Lazy stream for copy records, `block_on` in tests | #4, #6 |
| `serde_json` | 1 | Machine-readable diff and history output | #4 |
| `tempfile` | 3 | Contract test stores | #6 |
| Python stdlib | 3 | License gate in `scripts/release/package.py` | #65 |

### Development Tools

| Tool | Purpose | Notes |
|------|---------|-------|
| Rust `#[test]` | Contract tests (#6) | Write one set of functions over `&dyn Backend`. Run it on `SimpleBackend` (reference) and `SliceBackend`. Add a small fake only for failure injection. |
| Shell suites in `tests/` | Command behavior (#4, #10, #11) | Drive the built binary. Most do not run in hosted CI (`.planning/PROJECT.md`). |

## Installation

No `Cargo.toml` or `Cargo.lock` change is needed.

## What jj already provides

### Commands and APIs

| Need | Command | API and source | SliceVCS work |
|------|---------|----------------|---------------|
| Status | `status` | `cli/src/commands/status.rs:99` | Copy records. Staged versus working: see below |
| Tree diff | `diff`, `diff --summary`, `-T` | `cli/src/commands/diff.rs:138,173`; `MergedTree::diff_with_copies` | Copy records |
| Immutable diff as JSONL | `diff-revisions` (SliceVCS) | `sv/metadata_diff.rs` | Add rename records with the same pairing function. It rejects conflicted trees (`sv/main.rs:467`). |
| Path history | `log <paths>`, `file annotate`, `evolog` | `default-index/src/revset_engine.rs:1363`; `lib/src/annotate.rs` | Rename following is missing |
| Merge | `new A B` (there is no `merge` command) | `cli/src/commands/new.rs:209` → `lib/src/rewrite.rs:54`; `core/src/merged_tree.rs:380`; `core/src/tree_merge.rs:53` | Policy and tests |
| Conflicts | `resolve --list`, `--tool :ours/:theirs/:builtin` | Conflict is a multi-term `root_tree` in the commit (`simple-stores/src/simple_backend.rs:367`); `cli/src/merge_tools/mod.rs:70-73` | Tests |
| Rebase | `rebase -b/-s/-r` with `--onto/-A/-B` | `compute_move_commits`, `move_commits` (`lib/src/rewrite.rs:545,558`) | Protection, tests |
| Cherry-pick | `duplicate X --onto Y` | `duplicate_commits` (`lib/src/rewrite.rs:951`; `cli/src/commands/duplicate.rs:200`) | Docs or a thin alias |
| Revert | `revert -r X --onto Y` | Three-term merge into a new commit (`cli/src/commands/revert.rs:166`) | Tests |
| Restore content | `restore --from/--into/--changes-in` | `cli/src/commands/restore.rs` | Tests |
| Recovery | `op log`, `undo`, `redo`, `op restore`, `op revert` | `cli/src/commands/undo.rs:196`, `operation/restore.rs:60`, `operation/revert.rs:79` | Protection, tests |
| Stale-destination CAS | `ref-state`, `publish-ref` (SliceVCS) | `sv/ref_publication.rs` | Reuse for atomic publication in #11 |

**Staged versus working changes (#4).** In a writable projected workspace, `status` snapshots first (`cli/src/commands/status.rs:73`), and the snapshot takes the staged overlay into the tree (`sv/projection.rs:323-331`). So `status` and `diff` consume the staging; `tests/writable_projection.sh:119-123` asserts this for `status`. Only `project-overlay-status` reports staging without a snapshot (`sv/main.rs:47-48`). #4 needs a read-only view of staged changes if users must see them without publishing.

**What the existing tests run.** Fixtures run `log`, `commit`, `describe`, `status`, `new` (also a clean two-parent merge, `tests/git_native_mirror.sh:96`), `bookmark create/set/delete` and `diff-revisions`. A search of `tests/*.sh` found no run of `diff`, `rebase`, `duplicate`, `revert`, `resolve`, `restore`, `undo`, `redo`, `op restore` or `op revert`.

Limits to record:

- `undo` cannot undo a merge operation; use `op restore` (`cli/src/commands/undo.rs:162`).
- SliceVCS blocks `op abandon` and `util gc` (`sv/main.rs:592-603`). Keep that.
- jj commands do not do compare-and-set. jj merges concurrent operations (`lib/src/repo.rs:457`). Use `publish-ref` where a stale destination must fail.

### Backend trait methods that matter

| Method | SliceVCS today | Who needs it | Action |
|--------|----------------|--------------|--------|
| `get_copy_records` | Delegates (`sv/backend.rs:224-226`) to an empty stream (`simple-stores/src/simple_backend.rs:343-349`) | `status`, `diff`, `show`, `log -p`, templates (`cli/src/diff_util.rs:668,710`) | **Implement it** |
| `read_copy`, `write_copy`, `get_related_copies` | Delegates to `Unsupported` (`simple_backend.rs:250-263`) | Only `MergedTree::diff_with_copy_history` (`core/src/merged_tree.rs:366`). A search of `lib/src` and `cli/src` found no caller. | **Do not implement** |
| `gc` | Refuses (`sv/backend.rs:227-230`) | Maintenance only | Keep |
| Read and write of file, tree, symlink, commit | Supported | Merge and rewrite | No change |

No command in the table above depends on an unsupported method to run. Copy tracking only degrades: a rename shows as delete plus add.

### How to implement copy records

Compute them at read time in `sv/backend.rs`:

1. Read the `root` and `head` commits and walk both trees. Skip equal subtree IDs.
2. Pair removed and added regular files that have an identical `FileId`.
3. Define the order for many-to-one and one-to-many matches, so output is deterministic. Skip empty files.
4. Return a lazy stream. The method is not `async`, but the stream can be.

This needs **no store format change and no payload reads**. It follows the Git backend, which also compares the two end trees (`git-backend/src/git_backend.rs:1478`).

Limits:

- Renamed symlinks cannot be reported, because `CopyRecord` holds a `FileId` (`git_backend.rs:1501`).
- A rename with an edit shows as delete plus add. The Git backend uses 50% similarity through `gix`, which is not in SliceVCS's `Cargo.lock`. Decide in requirements whether #4 needs similarity. If yes, use `ContentDiff`, set a size limit, and accept payload reads.

### Where rename tracking does not reach

- **Merge and rebase ignore copy records.** `core/src/tree_merge.rs` and `lib/src/rewrite.rs` do not read them. Expect rename versus modify to become a delete/modify conflict at the old path plus an unchanged file at the new path. The directory-move and rename cases in #11 must state this result, or need new merge code. Implementing `get_copy_records` does not change merge.
- **Path history and annotate do not follow renames** (`revset_engine.rs:1446,1472`; `annotate.rs:160`). For #4, write a small SliceVCS walk that applies copy records commit by commit. `debug index-changed-paths` is an optional speed-up.

## Risks that change requirements

### 1. Binary files can be merged as text (#11)

Verified: when all sides differ, jj reads every side fully into memory and calls `files::try_merge` (`core/src/tree_merge.rs:436-462`). That function diffs by line (`core/src/files.rs:341`). No binary or NUL check is on this path.

Needs a run: two binaries with edits in different newline-separated regions are likely to merge without a conflict. This would break the #11 rule "divergent binaries conflict".

The same path serves merge, rebase, revert and duplicate. A `Backend` cannot tell that a write comes from a merge. Options: an upstream jj change, or a guard in SliceVCS after the merge. A local patch of the pinned jj changes the pin policy. Test this first, then decide. No crate solves it.

### 2. Data model has no hard links, ACLs or full modes (#4, #11)

`TreeValue` has only `File { executable }`, `Symlink`, `Tree` and `GitSubmodule` (`core/src/backend.rs:399-417`). Paths are UTF-8 (`core/src/repo_path.rs:16`). The hard link, ACL and raw-name cases need a format change. Recommend: declare them out of scope in the #6 contract.

### 3. Published bookmarks are not protected (#10)

- Default `immutable_heads()` is `trunk()`, tags and untracked remote refs (`cli/src/config/revsets.toml:45-49`). A local bookmark is not in it.
- `--ignore-immutable` bypasses the check (`cli/src/cli_args.rs:111`).
- `undo`, `redo`, `op restore` and `op revert` do not call `check_rewritable`. They set the view directly, so they can move a published bookmark back.
- Bookmark commands do not call `check_rewritable` (none of `cli/src/commands/bookmark/*.rs`). `set` and `move` refuse a backwards move only until `--allow-backwards` is passed (`set.rs:85`, `move.rs:126`). `delete`, `forget` and `rename` can drop the name.
- The rebase, abandon and undo command files use no confirmation prompt.

Integration points: `CliRunner::add_extra_config` for an `immutable_heads()` default (`cli/src/cli_util.rs:4467`; user config can override it), and the existing dispatch hook (`sv/main.rs:587`). The config default only guards commit rewrite. For bookmark and operation commands, the dispatch hook is the enforcement point.

Needs a run: after a published bookmark moves back or is dropped, what `publish-ref` (fast-forward only, `sv/ref_publication.rs:180-186`) and the mirror do.

### 4. Projected workspaces cannot hold conflicts (#10, #11)

- `init-slice` and `import-git` use the normal local-disk working copy (`lib/src/workspace.rs:413`). jj conflict markers apply there.
- The projected working copy rejects conflicted trees (`sv/projection.rs:308-316`) and `reset` to a different tree (`sv/projection.rs:339`).
- jj commits the operation before it updates the working copy (`cli/src/cli_util.rs:2041-2058`).

Needs a run: a merge or rebase that leaves `@` conflicted in a projected workspace is likely to publish the operation, then fail and leave the workspace stale. Define this behavior or block it.

### 5. jj allows conflicted commits (#11)

"Unresolved conflicts cannot be committed implicitly" does not match jj. Write the rule as "cannot be published". `publish-ref` already refuses (`sv/ref_publication.rs:87-89,190-191`). The mirror also refuses conflicted trees (`sv/native_git.rs:653`). Needs a run: whether a conflicted ancestor blocks the mirror after a child resolves it.

### 6. "Deterministic" depends on settings and merge base (#11)

- File merge output depends on `MergeOptions { hunk_level, same_change }` (`core/src/files.rs:281-286`). They come from the user settings `merge.hunk-level` and `merge.same-change` (`config/src/settings.rs:288-295`). Defaults are `line` and `accept` (`config/src/config/misc.toml:18-22`). Two users can get different results. The #6 contract must fix these values or record them as inputs.
- No setting disables content merging (comment at `config/src/settings.rs:290`).
- With several common ancestors, jj merges them recursively (`core/src/commit.rs:313-385`; reached through `lib/src/rewrite.rs:54-63`). There is no manual base selection in `new`. Parent order is an input. Test for identical tree IDs across repeated runs.

### Interruption and the #6 contract

- jj syncs file data before the rename, with no directory sync in that function (`local-util/src/file_util.rs:334-370`). SliceVCS adds directory syncs only on its own publish paths (`sv/backend.rs:65-80`). "No abort journal" rests on operations being atomic; the state on disk after an interrupted rebase or merge needs a run.
- Nothing recommended here needs a store format bump. Conflicts are extra `root_tree` terms (`simple-stores/src/simple_backend.rs:367`), and copy records are computed.
- Not researched: the SliceFS API inventory that #6 asks for, and the seam for a fake content store (`sv/backend.rs:29` holds a concrete `ChunkStore`).

## License notices (#65)

### Facts

The published v0.3.0 `DEPENDENCIES.json` lists 359 packages. **12 have an empty notice list, not 3.**

- 9 are SliceFS path crates: `chunk-store`, `metadata`, `object-core`, `pools`, `prolly`, `slicefs`, `slicefs-traits`, `storage`, `storage-engine`. Their licenses ship once in `third-party/slicefs/` (`scripts/release/package.py:90-96`).
- 3 are crates.io crates: `ratatui-termina`, `vtparse`, `wezterm-input-types`. Their `.crate` files contain no license file (archive listings checked; checksums match `Cargo.lock`).

A plain "fail on empty" gate would fail on the SliceFS crates.

### Canonical upstream files

Fetched at the commit recorded in each crate's `.cargo_vcs_info.json`.

| Crate | Repository and commit | File | SHA-256 | Copyright |
|-------|----------------------|------|---------|-----------|
| `ratatui-termina` 0.1.0 | [ratatui/ratatui `e665c36cb14752a61cd777fbd06dbef8474f2add`](https://github.com/ratatui/ratatui/blob/e665c36cb14752a61cd777fbd06dbef8474f2add/LICENSE) | `LICENSE` (root) | `50eb43e8d742c9c61a9391e42b2184fce54dbd1893a1bb1c85b8c9ee217ab1f5` | Florian Dehau; The Ratatui Developers |
| `vtparse` 0.6.2 | [wezterm/wezterm `edeae72b5fc55c7fa4aa1d08bbefd08c5493f757`](https://github.com/wezterm/wezterm/blob/edeae72b5fc55c7fa4aa1d08bbefd08c5493f757/LICENSE.md) | `LICENSE.md` (root) | `37db33bbbd7348969eda397b89a16f252d56c1ca7481b6ccaf56ccdcbab5dcca` | Wez Furlong |
| `wezterm-input-types` 0.1.0 | [wezterm/wezterm `d5ca5509b95edc31291ba29bd1fcbf3f0b12c92d`](https://github.com/wezterm/wezterm/blob/d5ca5509b95edc31291ba29bd1fcbf3f0b12c92d/LICENSE.md) | `LICENSE.md` (root) | same as `vtparse` | Wez Furlong |

The crate subdirectories have no license file of their own. Copy each file verbatim, including the font notes at the end of the WezTerm file.

### Method: checked-in files plus a stdlib gate

1. Commit the texts under a directory such as `third-party-licenses/<name>-<version>/`, with repository, commit, path and SHA-256.
2. In `package.py`, use an override when a crate ships no notice.
3. Let a package pass without its own notice only if it has `source: null`, its manifest is under `../slicefs/`, and the SliceFS licenses were copied. Record that reference in the inventory.
4. Fail on any other empty list. Fail also on an override that matches no locked package, so version bumps are noticed.

The release inventory comes from `cargo metadata --locked --format-version 1` (`docs/release.md:17`). The gate needs no network. A search of `.github/` and `tests/` found no caller of `package.py`, so add a fixture test for the gate.

## Alternatives Considered

| Recommended | Alternative | When to Use Alternative |
|-------------|-------------|-------------------------|
| Exact-ID copy records | Similarity with `ContentDiff` | Requirements demand rename-with-edit |
| Computed copy records | jj `CopyHistory` objects | Later, if renames must be recorded at write time. Needs new stored objects, a format plan, and CLI support that 0.48.0 does not have. |
| `duplicate` and `revert` | New SliceVCS subcommands | Only for a different user name or an added safety check |
| `SimpleBackend` as test reference | jj `testing` feature and test utilities | Not advised. The feature enables the Git backend (`jj/lib/Cargo.toml:84`). |
| Checked-in license texts | `cargo-about` or similar | If many crates lack texts. Its behavior for missing files was not verified here. |

## What NOT to Use

| Avoid | Why | Use Instead |
|-------|-----|-------------|
| `gix`, `jj-git-backend`, or jj's `git` feature for rename detection | Large new graph; the Git backend's code works on Git trees | Own pairing in `SliceBackend` |
| `similar`, `imara-diff`, `diffy` or another diff or merge crate | Would give a second merge or diff behavior | `jj_core::diff`, `jj_core::files` |
| A SliceVCS merge, rebase or undo engine | Duplicates jj, which owns these semantics | jj commands plus guards |
| A custom merge-in-progress or abort journal | jj records conflicts in commits and recovery in the op log | `op log`, `undo`, `op restore` |
| Generic MIT text made from SPDX | Loses the copyright holder | Upstream files above |

## Stack Patterns by Variant

**If the binary merge test shows silent merging:**
- Hold #11 acceptance until a guard or upstream change is chosen.
- Because saved content must not change silently.

**If #4 accepts exact renames only:**
- No payload reads and no size limits are needed.
- Because equal `FileId` proves equal bytes.

## Version Compatibility

| Package A | Compatible With | Notes |
|-----------|-----------------|-------|
| jj-lib 0.48.0 | jj-cli, jj-core, jj-simple-stores 0.48.0 | One sibling checkout. Keep them together. |
| Computed copy records | Store formats 1, 4, 5, 6 | Read-time only. Read trees through `SliceBackend` so packed and gitlink trees work. |

## Verified and not verified

**Verified by reading source or artifacts:** which commands are registered and which APIs they call, the copy-record delegation, the merge code path, default immutable heads, projected working-copy refusals, the v0.3.0 inventory, the crate contents and the upstream license files. Registration does not prove that a command works on `SliceBackend`.

**Needs a run:**

1. Binary three-way merge result.
2. `status` and `diff` output after `get_copy_records` is implemented, including conflicted commits.
3. The exact conflict from rename versus modify and from directory moves.
4. Projected workspace behavior when `@` becomes conflicted, and after `undo`.
5. Mirror behavior with a conflicted ancestor.
6. `resolve --tool :ours/:theirs` on binary conflicts.
7. The package gate against a real v0.4.0 inventory.
8. Each command in the table on a native repository, for each store format (1, 4, 5, 6).
9. `publish-ref` and the mirror after a published bookmark moves back or is dropped.
10. State on disk after an interrupted rebase or merge.

## Sources

- Pinned jj 0.48.0 and SliceFS source (paths above) — HIGH
- SliceVCS source, `scripts/release/package.py`, `docs/release.md` — HIGH
- `gh issue view` 4, 6, 10, 11, 65 — HIGH
- Published v0.3.0 release archive, `third-party/DEPENDENCIES.json` — HIGH
- crates.io API and `.crate` archives for the three crates — HIGH
- GitHub contents at the commits in the license table — HIGH

---
*Stack research for: SliceVCS v0.4.0 local merge and recovery*
*Researched: 2027-01-01*
