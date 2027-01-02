# Pitfalls Research

**Domain:** Version control: status, diff, merge, history rewrite and recovery on SliceVCS (milestone v0.4.0)
**Researched:** 2027-01-01
**Confidence:** HIGH for facts marked **Verified** (read in source or in the published package). LOW for items marked **Suspected** until a run shows them. No build or test ran.

## How to read this file

- Source files with no directory are in `crates/slicevcs-cli/src/`.
- `jj:` means the pinned Jujutsu 0.48.0 source, commit `7c41378`.
- "Phase to address" gives the GitHub issue that must prevent the pitfall. Suggested order: #6, #4, #11, #10. Issue #65 is independent.
- Rows in the tables come from a read of the code and were not run, unless a row says more. The mirror rows about signing and working-copy commits are inferences.
- Terms: "projected workspace" is the SliceVCS working copy with no files on disk (`projection.rs`). "Overlay" is private staged edits on a pool commit (`pooled_overlay.rs`). "Mirror" is the one-way Git copy.

**The most important fact:** Jujutsu already gives this binary `rebase`, `revert`, `duplicate`, `resolve`, `undo`, `redo`, `op restore` and `op revert`. The dispatch hook blocks only `util gc` and `op abandon` (`main.rs:595`). So #10 and #11 are not mainly new commands. The main work is to make the existing commands safe with the mirror, publication, overlays and the projected workspace.

There is no `cherry-pick` or `reset` command. `jj duplicate --onto` and `jj restore` or `jj op restore` are the near equivalents.

## Critical Pitfalls

### Pitfall 1: No published commit is protected from rewrite

**What goes wrong:**
`rebase`, `describe`, `squash` or `abandon` can rewrite a commit that `publish-ref` published or that the mirror sent to Git. Local bookmarks follow the new commit, so the fast-forward rule of `publish-ref` is bypassed. `jj bookmark set --allow-backwards` bypasses it too.

**Why it happens:**
**Verified.** The default `immutable_heads()` is `trunk() | tags() | untracked_remote_*()` (`jj:cli/src/config/revsets.toml:45`). `trunk()` needs a remote bookmark, else it is `root()` (`:27`). The build has no `git` feature (`jj-cli` has `default-features = false`), so there are no remotes. Only tags and the root are immutable.

**How to avoid:**
- Define "protected" in #6: for example, every ancestor of each mirrored or published head.
- `publish-ref` heads can come from a scan of the operation log: each receipt stays on its operation, and pruning is blocked. Publications made with `bookmark set` have no receipt. Mirrored commits are in the mirror map.
- Add an `immutable_heads()` config layer (`add_extra_config`, `jj:cli/src/cli_util.rs:4467`). It covers only commands that call `check_rewritable`.
- Also add a check in the dispatch hook. It is necessary for `bookmark set`, `bookmark move`, `undo` and `op restore`, which do not call `check_rewritable`.
- Say clearly that this is a guard and not a security boundary. User config and `--ignore-immutable` can bypass it.

**Warning signs:** A test rebases a published bookmark and gets exit 0.

**Phase to address:** #10 (rule in #6).

---

### Pitfall 2: Rewrite, undo or op restore blocks the mirror permanently

**What goes wrong:**
The bookmark moves to a commit that does not descend from the Git ref. The mirror refuses with "Git ref would need a rewrite" (`native_git.rs:728`, `native_git/worker.rs:300`). The worker marks the intent `permanent`. `--retry` fails again.

**Why it happens:**
**Verified.** `undo` and `op restore` copy `local_bookmarks` from the old view (`jj:cli/src/commands/operation/mod.rs:110`). Rebased commits get new native IDs. The mirror never forces, and the remote push never forces (`native_git/remote.rs:544`).

**How to avoid:**
- Do not add a force push. Keep the refusal.
- Before a command moves a mirrored bookmark backward or sideways, tell the user the result and ask for explicit confirmation.
- Document the two recoveries: return to the old tip (`redo`), or configure a new, different destination.
- Decide what the remote mirror does. Its ref keeps the old history, so it probably needs a new ref (**Suspected**).

**Warning signs:** `mirror outbox` shows `permanent` after `undo`. Fixture: sync A then B, `undo`, run the worker, then `redo` and run it again.

**Phase to address:** #10.

---

### Pitfall 3: Rewrite or undo strands overlay edits and makes receipts stale

**What goes wrong:**
1. An overlay is bound to a commit, a bookmark and an operation ID. Any new operation, even an unrelated one, makes `overlay-publish` refuse.
2. If a rebase, `describe`, `abandon` or `undo` hides the base commit, `overlay-put` and `overlay-read` also fail. The staged files stay on disk, but no command can read them.
3. No command lists the staged paths (`main.rs:79-93` has init, publish, put, delete, read). The repository keeps no list of overlay directories, so a rewrite command cannot warn.
4. A `publish-ref` retry reads the receipt of the current head operation only (`ref_publication.rs:112-137`). The receipt stays in the log, but after any later operation a retry does not find it. After `undo`, a "published" result is no longer true.

**Why it happens:**
**Verified.** `Overlay::open` calls `pooled_revision::open` (`pooled_overlay.rs:86`), which accepts only commits reachable from visible heads (`pooled_revision.rs:66-89`). The design was made when rewrite was not a supported workflow.

**How to avoid:**
- Add `overlay-status` that lists staged paths and works with a hidden base.
- Keep the base commit visible, or let read access accept a base from operation history.
- Do not let `undo` or `op restore` claim to restore overlays, mirror state or Git refs. State this in the command text and the docs.
- Do not copy old receipts into new operations.

**Warning signs:** "commit is not reachable from this repository's current published heads". Fixture: `overlay-put`, rebase the base, `overlay-read`.

**Phase to address:** #10.

---

### Pitfall 4: A rewrite silently drops force-added files from the Git mirror

**What goes wrong:**
In `gitignore` mode, `mirror add -f` is keyed to one native commit ID. `rebase` or `duplicate` makes a new ID with no force-add record. If the parents in Git do not already track the ignored path, the mirror omits the file and reports success.

**Why it happens:**
**Verified** for the key: `self.forced.get(&key)` where `key` is the commit ID (`native_git.rs:655`). **Suspected** for the end result.

**How to avoid:** When a commit with a force-add record is rewritten, refuse the sync, or carry the record to the new commit with explicit user action. Never omit without a message.

**Warning signs:** `excluded_paths` rises after a rebase. Fixture: capture an ignored file, force-add, rebase before the first sync, compare the Git tree.

**Phase to address:** #10.

---

### Pitfall 5: "Conflicts cannot be committed implicitly" is not true in Jujutsu

**What goes wrong:**
Jujutsu stores conflicts inside commits, and `rebase` succeeds with conflicts. Issue #11 asks for the opposite. The product parts disagree:
- `publish-ref` checks only the target tree (`ref_publication.rs:191`). A resolved child of a conflicted commit publishes.
- The mirror checks every commit in the ancestry (`native_git.rs:653`). The same bookmark then fails, and it stays failed.
- `diff-revisions` (`main.rs:467`), pooled mount and pinned read refuse conflicted trees.

**Why it happens:**
**Verified.** A fix in a child commit leaves the conflicted parent in history. Only a rewrite of the conflicted commit removes it.

**How to avoid:**
- Decide in #6: conflicts are allowed in local history but never in the ancestry of a published or mirrored head.
- Enforce that rule in one shared function for `publish-ref`, `overlay-publish` and `mirror sync`.
- Show the user that `squash` into the conflicted commit keeps the history mirrorable.

**Warning signs:** "conflicted native tree cannot be mirrored" for a tip with no conflict.

**Phase to address:** #11 (rule in #6).

---

### Pitfall 6: A conflict can leave the projected workspace stuck

**What goes wrong:**
A `rebase`, `edit` or `new` selects a conflicted commit in a projected workspace. The operation is published, then the checkout fails. The workspace is stale, and `workspace update-stale` fails the same way.

**Why it happens:**
**Verified** in parts: Jujutsu commits the operation before it updates the working copy (`jj:cli/src/cli_util.rs:2043`, then `:2052`). `select()` refuses an unresolved tree (`projection.rs:308-316`), `recover()` calls `select()` (`:347`), and `projection.json` holds one tree ID only. **Suspected:** the full stuck state.

**How to avoid:**
- Choose in #6: either projected workspaces represent conflicts (a new state version), or commands refuse before they publish.
- Document the way out: `undo` or `op restore` from another workspace, or with `--ignore-working-copy`.

**Warning signs:** "projection supports resolved trees only" after a rebase. Fixture: make a rebase conflict in a projected workspace, then run `status` and `workspace update-stale`.

**Phase to address:** #11.

---

### Pitfall 7: Saved conflict files resolve the conflict without intent

**What goes wrong:**
In the default workspace, conflicts are files with markers. The next command reads them back:
- If the markers are missing or damaged, the whole text is stored as the resolved file. Stray marker lines go into history.
- For a symlink or type conflict, the file on disk is only a description. Edits to it are ignored.

If someone adds conflict files to the FUSE mount, these are worse:
- `O_TRUNC` on open publishes an empty file at once (`projection_fuse.rs:227`).
- Each `write` stages the full file, so a partial save looks like a resolution.
- Safe-save rename puts the temporary file value on top of the conflict value.

**Why it happens:**
**Verified.** `update_from_content` stores a plain file when it finds no valid markers (`jj:core/src/conflicts.rs:1089`). It needs the marker length that was stored per file at checkout (`jj:local-working-copy/src/local_working_copy.rs:2128-2134`). The non-file branch returns the old value (`:2161-2163`). The FUSE layer has no such logic. Today it refuses conflicted paths (`projection.rs:168`, `:220`), which is safe.

**How to avoid:**
- Keep the FUSE refusal in v0.4.0.
- If FUSE conflicts are added, reuse `update_from_content`, store the marker length, and stage only on an explicit resolve step.
- Before publication, reject files with leftover markers, or warn.

**Warning signs:** `resolve --list` is empty but the file has `<<<<<<<`. Fixture: delete one marker line, save, run `status`.

**Phase to address:** #11.

---

### Pitfall 8: Binary files merge as text, and large files fill memory

**What goes wrong:**
Two sides change different parts of a binary file that contains newline bytes. The merge "succeeds" with bytes that neither side wrote. Large files are loaded fully, once for each side and base.

**Why it happens:**
**Verified.** `try_resolve_file_conflict` reads every term into a `Vec` (`jj:core/src/tree_merge.rs:441`) and calls `files::try_merge` (`:451`). The merge splits by line with no binary check and no size limit (`jj:core/src/files.rs:332-341`). The corrupt result is **Suspected**; it follows from the code.

**How to avoid:**
- Decide in #6 how to enforce "divergent binary means conflict" (#11). `rebase`, `revert` and `new` call this code inside Jujutsu, and the `Backend` trait has no merge hook. Options: a patch in the pinned Jujutsu, an upstream change, or a check after each transaction that rejects such results.
- Do not write a product-only `merge` command that has the rule while `rebase` does not.
- Set a size limit above which a divergent file is a conflict.
- Remember the other limits: conflict files in the default workspace, and 64 MiB for FUSE edits (`projection_fuse.rs:11`).

**Warning signs:** A merge of two images or archives reports no conflict. Fixture: base of seeded random bytes, side A changes the start, side B changes the end, compare hashes.

**Phase to address:** #11.

---

### Pitfall 9: Merge does not follow renames

**What goes wrong:**
Side A renames `a` to `b`. Side B edits `a`. The result has a delete/modify conflict at `a` and a clean, old copy at `b`. A user who deletes `a` loses the edit in the result.

**Why it happens:**
**Verified.** `merge_trees` matches entries by path name only (`jj:core/src/tree_merge.rs`, `process_tree`). Rename display in `diff` does not change merge.

**How to avoid:** State this in #6 and #11 as v0.4.0 behaviour. Add a test that expects the conflict. In the conflict report, name the probable rename target. Do not move edits between paths from a guess.

**Warning signs:** Tests named "rename conflict" that only check "no crash".

**Phase to address:** #11.

---

### Pitfall 10: Mode, symlink and type conflicts have no resolve tool

**What goes wrong:**
`resolve` refuses non-file conflicts and executable-bit conflicts (`jj:cli/src/merge_tools/mod.rs:372`, `:377`). It also refuses more than two sides for external tools (`:394`). A directory/file clash is one conflict that hides a whole subtree.

**Why it happens:**
**Verified.** Content merge runs only when all terms are files and the executable bit resolves (`jj:core/src/tree_merge.rs:368-415`).

**How to avoid:**
- For each conflict type in #11, name the command that resolves it (`restore`, `file chmod`, manual replace) and test it.
- State in #6 that trees hold no hard links and no ACLs. The #11 rules for them have nothing to merge. Names are UTF-8 only.
- Test: exec against content, symlink against symlink, symlink against file, file against directory, delete against chmod.

**Warning signs:** A conflict that `resolve --list` shows and no documented command can remove.

**Phase to address:** #11.

---

### Pitfall 11: Rename detection is stored in the tree, or it guesses wrong

**What goes wrong:**
- A developer records renames in `copy_id`. `write_copy` is unsupported (`jj:simple-stores/src/simple_backend.rs:256`), the mirror refuses a real `copy_id` (`native_git.rs:571`), and the retention inventory fails (`retention.rs:220`). A new `copy_id` also changes tree IDs.
- Empty files, license headers and copied lock files give many equal candidates. The pairing is then arbitrary.
- Similarity scores compare many removed files with many added files and read all of them.
- `diff-revisions` streams records. Rename pairs need all adds and removes first. Partial output at `--max-changes` changes its meaning.
- In the default workspace, a new file over 1 MiB is not tracked. A rename of a large file then records only the delete.

**Why it happens:**
**Verified.** `SimpleBackend` returns no copy records (`jj:simple-stores/src/simple_backend.rs:343`). Jujutsu gets its heuristic detection from the Git backend. The 1 MiB limit is the Jujutsu default `snapshot.max-new-file-size` (`jj:cli/src/config/misc.toml:60`). The product does not change it; only test scripts raise it (`tests/smoke.sh:13`, `tests/multi_root_pool.sh:26`).

**How to avoid:**
- Derive renames at diff time. Never write them to history.
- Tier 1: equal `FileId`, with no payload read. Report a rename only for a one-to-one match. Else report add and remove, or use a documented stable tie-break.
- Make similarity an opt-in with limits on files and bytes. Label the result as inferred.
- Put tier 1 in `SliceBackend::get_copy_records` (`backend.rs:224`) so `status` and `diff` use it.
- Decide the large-file limit. Set a product default, or show the untracked path as a warning in `status`. Test `mv` of a large file.
- Change the output format name from `slicevcs-metadata-diff-v1` (`metadata_diff.rs:118`) when `renamed` is added.

**Warning signs:** Different rename pairs on two runs or on v1 and packed stores. `copy_metadata_changed: true` in native history.

**Phase to address:** #4.

---

### Pitfall 12: The "no payload read for equal trees" rule breaks without a failing test

**What goes wrong:**
New status or history code reads file bytes although trees prove that nothing changed.

**Why it happens:**
**Verified.**
- `metadata_diff.rs:120` prints `"file_payload_reads":0` as a constant. A new read does not change it.
- Path history through Jujutsu merges the parents of a merge commit. It calls `resolve_file_values`, which can read content (`jj:default-index/src/revset_engine.rs:1443-1455`).
- The read trace `FILE_READ_TRACE` exists only in unit tests (`backend.rs:19`, `:175`). `Projection::file_len` and `range` do not use it (`projection.rs:489-505`).
- A mode-only change, or a similarity score, can tempt code to open both files.

**How to avoid:**
- Compare tree IDs, then `TreeValue`, before any read.
- Write contract tests that assert an empty trace. Copy the pattern of `gitignore_selection_never_reads_ignored_payload` in `native_git.rs`.
- Count reads at run time, or remove the constant field.
- Define the rule for merge commits in #6.

**Warning signs:** `status` time grows with file size. A read trace is not empty for two equal roots.

**Phase to address:** #4.

---

### Pitfall 13: Criss-cross merges get one chosen base, or unstable conflicts

**What goes wrong:**
A product helper picks one common ancestor and merges to a different result than `rebase` does. Recursive bases can produce conflicts with more than two sides.

**Why it happens:**
**Verified.** Jujutsu merges all common ancestors recursively (`jj:core/src/commit.rs:313-380`). Merge options come from user settings (`main.rs:244`, `:527`), so two users can get different results from equal inputs.
**Suspected:** the order of conflict terms depends on local index order, so tree IDs of conflicts can differ between two copies.

**How to avoid:**
- Call `merge_commit_trees`. Do not write a base selector.
- Fix the merge options that the product relies on, or record them.
- Test criss-cross history twice, with commits created in different order. Compare tree IDs.

**Warning signs:** "Deterministic" tests that use only one base.

**Phase to address:** #11.

---

### Pitfall 14: Concurrent operations and interruption need no sequencer, but they need rules

**What goes wrong:**
- A developer builds Git-style `--continue` and `--abort` state. It is a second source of truth.
- `publish-ref` reports success. A long `rebase` from an older base then publishes. The next normal command merges the two operations, and the bookmark can become conflicted.
- Product commands refuse two operation heads (`ref_publication.rs:72-76`), while any normal `jj` command merges them.
- In a pool, each normal command holds an exclusive lease. One pooled mount blocks `rebase`, and a long `rebase` blocks every other command.
- A writable mount checks only its own `projection.json` (`projection.rs:402`). It can accept writes after another workspace rewrote its commit (**Suspected**: the edits become a divergent commit).
- `status` in a projected workspace snapshots the overlay. This makes a new operation, and open FUSE writers get `ESTALE` (`projection_fuse.rs:129`).

**Why it happens:**
**Verified** unless marked. A Jujutsu rebase is one transaction: objects are written, then the operation head moves once. Before that move, an interrupt leaves only unused objects. After it, the working copy is stale and `auto-update-stale` is false. The head store adds the new head before it removes the old one, so two heads can remain.

**How to avoid:**
- Define recovery as: inspect `op log`, then `workspace update-stale`, `undo` or `op restore`. Add no rebase state file.
- Document the limit of `publish-ref` against other writers (see `docs/design/conditional-ref-publication.md`).
- Kill tests at three points: before the head move, between add and remove, before the checkout.
- Do not claim power-loss safety. Product paths sync directories explicitly (`backend.rs`, `sync_projected_tree`). Upstream rebase does not use them.
- Say which status is read-only: `project-overlay-status` is, `status` is not. #4 asks to show working, staged and committed changes separately.

**Warning signs:** Conflicted bookmarks after parallel agents. "pool busy". `ESTALE` after `status`.

**Phase to address:** #10 (status part in #4).

---

### Pitfall 15: A feature or a recovery step needs operation-log pruning

**What goes wrong:**
Recovery text tells the user to run `op abandon` or `util gc`. Both are blocked. Or a developer opens the block to fix a large store or a bad operation.

**Why it happens:**
**Verified.** `util gc` removes operation data before it calls the backend, so the hook must block it (`docs/design/history-retention-inventory.md`). Stored operation IDs point into the log: `projection.json`, `overlay.json` and the mirror outbox. The mirror observer reads operations without a lock because nothing is pruned.

**How to avoid:**
- Keep the block. Add a test for `util gc`, `op abandon` and an alias of each.
- The hook matches command names (`main.rs:595`). Check for new destructive commands at each Jujutsu pin update.
- Accept that each failed merge, rebase and publication keeps objects. The retention inventory stops at 1,000,000 objects by default.

**Warning signs:** A plan with the words "clean up old operations".

**Phase to address:** #10, #6.

---

### Pitfall 16: A green run on macOS says nothing about the Linux code

**What goes wrong:**
- `init-slice` makes Jujutsu's local working copy, which writes conflicts to disk. A conflict test passes there. The projected workspace still refuses conflicts.
- `native_git/worker.rs` and `remote.rs` compile only on Linux. A new field in `Converter`, `Map` or `Intent` builds on macOS and fails on Linux.
- The CI path filter does not list `projection.rs`, `projection_fuse.rs`, `ref_publication.rs`, `pooled_overlay.rs` or a new module (`.github/workflows/native-git-mirror.yml:5`). A PR that changes only those runs no Rust build.
- FUSE shell tests do not run in CI. The backend is in the binary crate (`lib.rs` exports three other modules), so tests in `tests/*.rs` cannot reach it.

**Why it happens:** **Verified.**

**How to avoid:**
- Make the #6 work include a Linux CI job for all of `crates/**` that runs `cargo test --locked`.
- Put contract tests in unit test modules, or export the backend.
- List in each phase which checks need the isolated Linux runner.
- Use byte comparisons and exact path lists. Do not depend on case or Unicode behaviour of the macOS file system.

**Warning signs:** A phase is "verified" with local runs only.

**Phase to address:** #6, then every issue.

---

### Pitfall 17: The license gate is wrong, or it still passes on nothing

**What goes wrong:**
1. **The count in #65 is too low.** **Verified** in the published v0.2.0 package: 12 of 359 packages have an empty notice list. Three are external MIT crates. Nine are SliceFS path crates: `chunk-store`, `metadata`, `object-core`, `pools`, `prolly`, `slicefs`, `slicefs-traits`, `storage`, `storage-engine`. A strict "fail on empty" rule fails on them at once. The package ships the SliceFS root licenses, but the inventory does not link them.
2. **Silent skips.** The script reads only the top level of a crate, and skips symlinks and files over 2 MiB without a message (`scripts/release/package.py:66-76`).
3. **Not empty is not enough.** One `NOTICE` or `COPYRIGHT` file, or an empty `LICENSE`, satisfies a count check.
4. **Wrong text.** A generic MIT text, or this repository's `LICENSE-MIT`, has the wrong copyright holder.
5. **Wrong input.** `--metadata` is not compared with `Cargo.lock` (`:55`). An old or short file passes. The sibling revisions are recorded, not checked (`:102-103`).
6. **No test.** The script is top-level code, so the license step cannot be unit tested.

**How to avoid:**
- Take each missing text from the upstream repository at the commit in the crate's `.cargo_vcs_info.json`. **Verified** in crate archives whose SHA-256 matches `Cargo.lock` (none of the three contains a license file):

| Crate | Repository (`license = "MIT"`) | Commit |
|---|---|---|
| `vtparse` 0.6.2 | `wez/wezterm` | `edeae72b5fc55c7fa4aa1d08bbefd08c5493f757` |
| `wezterm-input-types` 0.1.0 | `wez/wezterm` | `d5ca5509b95edc31291ba29bd1fcbf3f0b12c92d` |
| `ratatui-termina` 0.1.0 | `ratatui/ratatui` | `e665c36cb14752a61cd777fbd06dbef8474f2add` |

- Check the copyright lines at those commits. A read of `main` (web, LOW) shows "Wez Furlong" for wezterm, and two lines for ratatui (Florian Dehau, and The Ratatui Developers).
- Keep an explicit override table: crate, version, file, source URL, SHA-256. A version change must fail until a person checks the new entry.
- Map SliceFS path crates to the SliceFS root licenses by name. Do not skip all path crates.
- Require a non-empty license file per package. For `MIT OR Apache-2.0`, include both texts.
- Compare the package set with `cargo metadata --locked`.
- Move the logic into a function. Test: no notice, empty file, notice only, symlink, unknown override version.

**Warning signs:** `"notices": []` in `DEPENDENCIES.json`. A gate that passes on the first run without a SliceFS mapping.

**Phase to address:** #65.

## Technical Debt Patterns

| Shortcut | Benefit | Long-term cost | When acceptable |
|---|---|---|---|
| Rename data in `copy_id` | Exact renames | Mirror and inventory fail; new tree IDs | Never in v0.4.0 |
| New merge or rebase engine | Full control | Two behaviours next to upstream commands | Never |
| Force option for the mirror | Easy recovery | Lost Git history | Never |
| Refuse conflicts in projected workspaces | Small scope | Users need a second workspace | v0.4.0, if refusal is before publication |
| Only exact-content renames | No reads, stable | Renames with edits show as add and remove | v0.4.0 |
| New fields in `Policy`, `Map`, `Intent` | Quick | Older binaries fail (`deny_unknown_fields`) | Only with a #6 version and rollback rule |

## Integration Gotchas

| Integration | Common mistake | Correct approach |
|---|---|---|
| Mirror with signing config | A rebase signs the new commits. The mirror refuses signed native commits (`native_git.rs:532`) | Test with signing on; document the limit |
| Mirror with working-copy commit | `undo` leaves the bookmark on a working-copy commit; sync is blocked (`native_git.rs:701`) | Show the reason in `status` |
| Store format marker | New state is added with no version; old binaries ignore it | Version every new state file (#6) |
| Packed and pooled stores | Tests run on v1 only | Run v1, v4, v5 and v6 |
| `metadata_diff` on conflicts | Status reuses it and fails on conflicted commits | Define conflict records in the output (#4) |

## Performance Traps

Thresholds are not measured.

| Trap | Symptom | Prevention | When it breaks |
|---|---|---|---|
| Full-file reads in merge | Out of memory | Size limit, binary check | Files near RAM size divided by 3 or more |
| `chunks.sync()` for each written file (`backend.rs:195`) | Slow rebase | Measure first; batch only with equal durability | Long stacks, many merged files |
| Backend concurrency 1 (`backend.rs:172`) | Slow wide merges | Measure first | Very wide trees |
| Similarity search | Status takes minutes | Opt-in, limits | Large directory moves |
| Path history with no pruning | Slow `log` | Stop at equal subtree IDs; paginate | Deep history |

## Security Mistakes

| Mistake | Risk | Prevention |
|---|---|---|
| Treat immutability as access control | Any local user config bypasses it | Call it a guard |
| Rebase removes a secret, and docs say it is gone | Old commits and Git objects stay | State that nothing is purged |

## UX Pitfalls

| Pitfall | User impact | Better approach |
|---|---|---|
| `undo` output does not mention mirror or overlays | The user thinks all state returned | Name what did not return |
| "permanent" with no next step | The mirror stays off | Print the two recoveries |
| Confirmation only on new commands | Upstream commands stay unguarded | Check in the dispatch hook |

## "Looks Done But Isn't" Checklist

- [ ] **Diff:** rename tests include two equal files, an empty file, and a rename with a mode change.
- [ ] **Status:** the read trace is empty for equal trees, also for a merge commit.
- [ ] **Merge:** divergent binaries conflict through `rebase` too, not only through one command.
- [ ] **Conflicts:** no conflicted commit can enter a published or mirrored ancestry.
- [ ] **Rebase:** tested on a mirrored bookmark, with an overlay on the base, and in a projected workspace.
- [ ] **Undo:** mirror outbox, receipt, overlay and Git ref are checked after it, not only the bookmark.
- [ ] **Recovery:** kill tests run on Linux.
- [ ] **Contract:** old binaries refuse new state and leave the store unchanged.
- [ ] **Licenses:** every package in the built archive has a non-empty license file.

## Recovery Strategies

| Pitfall | Cost | Steps (**Suspected** until tested) |
|---|---|---|
| Mirror `permanent` | LOW | `redo` to the old tip, or configure a new destination |
| Hidden overlay base | LOW | Put a bookmark on the old commit ID, then `overlay-read` each path |
| Stuck projected workspace | MEDIUM | `undo` from another workspace or with `--ignore-working-copy`, then `update-stale` |
| Conflicted ancestry | MEDIUM | `squash` the resolution into the first conflicted commit; new mirror destination if it was synced |
| Corrupt binary merge | MEDIUM | Sources stay in history; `restore` the file from one side |
| Release with a missing notice | HIGH | Publish a new version. Do not replace the old assets |

## Pitfall-to-Phase Mapping

| Pitfall | Phase (issue) | Verification |
|---|---|---|
| 16 macOS and CI gaps | #6 first | Linux job runs on every `crates/**` PR |
| Rules for 1, 5, 6, 8, 9, 10 | #6 | A written decision for each before code |
| 11, 12 | #4 | Rename matrix; empty read trace |
| 5 to 10, 13 | #11 | Conflict matrix with expected tree hashes |
| 1 to 4, 14, 15 | #10 | Fixtures with mirror, overlay and projected workspace; kill tests |
| 17 | #65 | Unit tests and a check of the built archive |

**Deeper research needed:** #11 for binary enforcement (pitfall 8). #10 and #11 for the projected workspace (pitfall 6).

## Sources

- Repository source and `docs/design/`, cited above. HIGH.
- Jujutsu 0.48.0 source at `7c41378`. HIGH.
- Issues #4, #6, #10, #11, #65 (read only). HIGH.
- `DEPENDENCIES.json` from the published v0.2.0 release archive. HIGH.
- SliceFS tree at the pinned commit `b09850e4`, for license files. HIGH.
- The three crate archives from `static.crates.io`, checksums equal to `Cargo.lock` (file list, `Cargo.toml.orig`, `.cargo_vcs_info.json`). HIGH.
- [wezterm LICENSE.md](https://raw.githubusercontent.com/wezterm/wezterm/main/LICENSE.md) and [ratatui LICENSE](https://raw.githubusercontent.com/ratatui/ratatui/main/LICENSE) on `main`, not at the crate commits. LOW.

---
*Pitfalls research for: SliceVCS v0.4.0 local merge and recovery*
*Researched: 2027-01-01*
