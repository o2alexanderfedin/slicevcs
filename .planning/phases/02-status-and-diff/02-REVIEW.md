---
phase: 02-status-and-diff
reviewed: 2027-01-02T08:07:21Z
depth: deep
files_reviewed: 20
files_reviewed_list:
  - .github/workflows/native-ignore.yml
  - .github/workflows/release-qualification.yml
  - crates/slicevcs-cli/src/backend.rs
  - crates/slicevcs-cli/src/main.rs
  - crates/slicevcs-cli/src/metadata_diff.rs
  - crates/slicevcs-cli/src/projection.rs
  - crates/slicevcs-cli/src/renames.rs
  - docs/build.md
  - docs/design/immutable-metadata-diff.md
  - docs/design/storage-and-vcs-contract.md
  - docs/design/writable-projection-staging.md
  - patches/jj-native-ignore.patch
  - scripts/bootstrap.sh
  - scripts/ci/native-ignore-hosted-fixtures.sh
  - tests/contract_interrupted_rebase.sh
  - tests/diff_reads.sh
  - tests/metadata_diff.sh
  - tests/path_history.sh
  - tests/renames.sh
  - tests/writable_projection.sh
findings:
  critical: 0
  warning: 2
  info: 4
  total: 6
  necessity: 0
status: issues_found
---

# Phase 2: Code Review Report

**Reviewed:** 2027-01-02T08:07:21Z
**Depth:** deep
**Files Reviewed:** 20
**Status:** issues_found

## Summary

Reviewed: `git diff origin/develop...00cffe1 -- . ':!.planning'`, by reading, with
the patched Jujutsu source and the pinned SliceFS source. Nothing was built or
run for this review. The logs of hosted run 53266275974 were read.

No BLOCKER. No input was found that loses a staged edit, hides a removed path or
pairs two files with different content. Both warnings are about merge commits:
a rename is shown in one view and not in another view of the same change.

Classification: WR and IN items are both **WARNING** in the two-level scheme. IN
items do not make the output of a command wrong. Each item was confirmed in the
source, but none was run.

Line numbers in `cli/`, `core/` and `default-index/` are those of the patched
Jujutsu source.

## Narrative Findings (AI reviewer)

## Warnings

### WR-01: Staged edits on a merge commit do not use the merge rule for renames

**Classification:** WARNING
**File:** `crates/slicevcs-cli/src/projection.rs:302-310`; `cli/src/commands/status.rs:105-115` and `cli/src/commands/diff.rs:218-228` (in `patches/jj-native-ignore.patch`); rule in `crates/slicevcs-cli/src/backend.rs:212-216`
**Issue:** For a committed merge, `merge_changes` pairs only paths that changed
against every parent. For staged edits, `tree_copy_records` gets only the joined
tree of the parents and the staged tree, and compares these two. The result can
be different for the same content, in both directions.

Failure case 1: commit `left` adds `x`, commit `right` adds `b`, both on the same
base. In a writable projection:
```
slicevcs new LEFT RIGHT
slicevcs project-read x > /tmp/x
slicevcs project-remove x
slicevcs project-write z /tmp/x
slicevcs status        # R {x => z}
slicevcs log -r @      # saves the staged edits
slicevcs status        # D x, A z
```
`x` does not exist in `right`, so it is not removed against every parent.

Failure case 2: the parents conflict in another file, and the merge commit `M`
resolves that conflict. After `edit M`, stage the move of a file that both
parents have. The joined tree is not resolved, so `tree_copy_records` returns
nothing and `status` shows an add and a removal. After the edits are saved, it
shows a rename.

No removed path is hidden. But this breaks the rule "merge commits pair only
paths that changed against every parent" and the sentence in
`docs/design/immutable-metadata-diff.md:110-111`, which has no exception for
staged edits. No test has staged edits on a merge.

**Fix:** Give the hook the tree of each parent, and use one rule for both cases:
```rust
// working_copy.rs: `from` has one tree for --from/--to, or one for each parent.
async fn tree_copy_records(&self, from: &[MergedTree], to: &MergedTree)
    -> BackendResult<Vec<CopyRecord>>;
```
Let `merge_changes` take tree IDs, not commit IDs, and call it from
`tree_copy_records` too. Add the first failure case to
`tests/writable_projection.sh`, before and after the save. If the difference is
wanted, write it under "Known limits".

### WR-02: `diff -r` over an ordinary merged branch shows no rename

**Classification:** WARNING
**File:** `cli/src/commands/diff.rs:203-216` (in `patches/jj-native-ignore.patch`); `crates/slicevcs-cli/src/backend.rs:212`; `docs/design/immutable-metadata-diff.md:107-112`
**Issue:** If the range has one parent commit and its head is a merge of that
parent, `diff -r` shows two trees, but asks for records with the IDs of the
parent and the merge. The backend then uses the rule for a merge against all its
parents. A rename that came from the other parent is dropped.

Failure case: `P1` has `x`. `P2` is a child of `P1` and moves `x` to `y`. `M` is a
merge of `P1` and `P2`, as from a merge without fast-forward.

| Command | Result |
|---------|--------|
| `slicevcs diff --summary -r 'P1..M'` | `D x`, `A y` |
| `slicevcs diff-revisions P1 M` | `renamed`, `x` to `y` |
| `slicevcs diff --summary -r P2` | `R {x => y}` |

The document names this limit only for `diff --from PARENT --to MERGE`. For
`-r` it names only "several heads or unrelated parents", which is not this case.
If `M` is `@` in a projection with any staged edit, the same range does show the
rename, because the two trees are compared (see WR-01).

Nothing is hidden, but DIFF-01 does not hold for a common range.

**Fix:** In `cmd_diff`, the two trees are known in both forms. Get the records
from the trees and not from the commit IDs if one parent is compared with a merge.
This needs a tree-level call that also works for on-disk workspaces, because
`tree_copy_records` returns nothing there. The smaller fix is the document:
"`diff --from PARENT --to MERGE`, and `diff -r` with one parent and a merge as its
head, can show an add and a removal where Git shows a rename."

## Info

### IN-01: The zero for a clean `status` does not hold for a merge commit

**Classification:** WARNING (documentation and measurement only)
**File:** `docs/design/immutable-metadata-diff.md:148,197-199`; `tests/diff_reads.sh` (`status-clean`); code `core/src/commit.rs:144-153`, `core/src/tree_merge.rs:368-460`, `default-index/src/revset_engine.rs:1426-1458`
**Issue:** `status`, `diff` and `log` show a merge against the joined tree of its
parents. To make this tree, Jujutsu reads the content of each file that both
parents changed. The table says "Clean working copy, `status`, 0" without the
condition that `@` has one parent.

Failure case: `left` and `right` change different lines of `f`. After
`slicevcs new LEFT RIGHT`, a clean `status` opens `f` three times (base and two
sides), at each call. `log f` does the same for this merge, although no commit is
conflicted. The document says this only for "a parent is conflicted on the path".

**Fix:** Write "one parent" in the table. Add: "If `@` is a merge and its parents
changed the same file, `status` and `diff` read that file to join the parents.
`log PATH` does so for each such merge." Add this case to `tests/diff_reads.sh`
with its measured number.

### IN-02: "They write no operation, commit, tree or index" is not true in every case

**Classification:** WARNING (documentation only)
**File:** `docs/design/writable-projection-staging.md:47`; `core/src/tree_merge.rs:302-312,453`; `default-index/src/store.rs:521-536`
**Issue:** No operation and no commit is written. The other two can be written:

- **Tree:** two commits `C1` and `C2` change different files on the same base.
  `slicevcs diff --summary -r 'C1|C2'` in a writable projection joins their trees
  and writes the joined tree to the store, if it is not there yet. If both change
  the same file, the joined file content is written too.
- **Index:** if the index of the operation is missing or damaged, loading the
  repository builds and saves it. `tests/writable_projection.sh:126` says so
  ("Writes the index, if it is not there yet") and avoids the case.

The staged edits are safe, and the new objects have no effect on history. The
saved-state check also leaves out `slice-chunks`, so it cannot see new content.

**Fix:** "They write no operation and no commit, and they do not change
`projection.json`. They can add a joined tree, its file content or a missing
index, as any read command does."

### IN-03: The counter does not count symlink targets

**Classification:** WARNING (test aid only)
**File:** `crates/slicevcs-cli/src/backend.rs:322,340`; `docs/design/immutable-metadata-diff.md:158-166`
**Issue:** Only `read_file` adds to `CONTENT_READS`. `read_symlink` does not.

Failure case: the only change is `link`, from `target-a` to `target-b`.
`SLICEVCS_REPORT_CONTENT_READS=1 slicevcs diff --git` prints both targets, and then
`slicevcs: content_reads=0`. The list "Not counted" does not name symlinks. The
measured cases have no symlink, so the numbers in the table stay right.

**Fix:** Count in `read_symlink` too, or add "symlink targets" to "Not counted".

### IN-04: The test of `status` during `project-write` can pass without an overlap

**Classification:** WARNING (no effect on a hosted result today)
**File:** `tests/writable_projection.sh:256-275`
**Issue:** The loop accepts each number of new files from 0 to 10. If all ten
writes end before the first `status`, each round sees 10 files and the test
passes, although nothing ran at the same time. In run 53266275974 there was an
overlap (1, 3, 4, 6, 7, 9 for plain trees), so today's result is good evidence.
**Fix:** Count the rounds with `seen` below 10, and fail if there is none. Or start
the writer again until one round sees a number between 1 and 9.

## Checked and found correct

**Staged view (`cli_util.rs`, `status.rs`, `diff.rs`, `projection.rs`)**

- The type of working copy selects the staged view, so an edit that is staged
  after the check is not saved by `status` or `diff`. The lock is dropped without
  `finish()`, and no transaction starts.
- The lock is taken before `projection.json` is read again. Base, staged tree and
  operation come from one atomic file. The stale check is the one that a snapshot
  uses. If the workspace moved forward after the load, the repository is loaded
  again at the newer operation.
- Several operation heads are read a second time under the lock and then refused.
  The command that the hint names does join the heads and keeps the edits.
- On-disk and read-only workspaces, `--ignore-working-copy` and `--at-op` take the
  old path. `diff` still prints the snapshot warnings there. All other commands
  save staged edits as before.
- Packed trees that another process wrote after the store was opened are found,
  because a miss loads the index again.
- Each `diff` form replaces the tree of `@` on the correct side.

**Renames (`renames.rs`, `backend.rs`, `copies.rs`)**

- The pairing order is Git's: added paths in byte order, same file name first,
  each source once, empty files never. The order of the input has no effect.
- A path cannot be both removed and added in one list, so no record can be a
  chain. The display drops a removal only if a record has this source, and both
  paths of each record are in the two trees that are shown. This was followed for
  one parent, merges, staged trees, file and folder swaps and path arguments.
- In a merge, each parent gets the same records, and Jujutsu drops the copies. A
  file with other content, another executable bit or another kind in one parent is
  not paired.
- `diff -r` asks for records only if the commit pairs match the trees. With
  several heads it shows an add and a removal.
- The ID of empty content comes from the same writer as file content. The content
  suite compares it for store formats 1, 4, 5 and 6.
- Copy records are used for display only. `absorb`, the diff editor, merge, rebase
  and the mirror do not ask for them.
- Work and memory have limits. A passed limit shows no renames in `status`, `diff`
  and `log`, as documented. A failed tree read is an error and is not swallowed.

**`diff-revisions` (`metadata_diff.rs`)**

- Only v2 is printed. All rows are collected, paired, counted and sorted by bytes
  before the first line. Twice the limit is enough for the walk, because one
  record uses at most two changes.
- If a rename takes the file side of a file and folder change, the folder side
  keeps its own record, and a removal comes first.

**Content read counter**

- All file reads of these commands go through `SliceBackend::read_file`. The
  positive control proves that the counter is active.
- The table in the document is equal to the log of run 53266275974 on `a6047f9`.

**Tests, pins and workflows**

- The comparison with Git uses the Git output and not a list made by hand. It
  checks both directions, and fails for a missing or an extra change.
- The fixtures keep exit codes, and the hosted script requires each new marker.
- The patch in the repository is equal to the patched source. Its tree is
  `54e66329a697f4289cbe6f7c12e477ca9da7d559`, and no old pin is left.
- `contract_interrupted_rebase.sh` now uses `log` to save the staged file. No other
  test needs `status` to save staged edits.

**Documents**

- The format table, the limits, the refusals and the path history lists agree with
  the code, except for WR-01, WR-02, IN-01, IN-02 and IN-03.

## Not checked

- No build, test or script was run for this review.
- The items in `deferred-items.md` are known and are not reported again.
- Time and memory for large trees and for merges with many parents. The plan
  summaries say that they were not measured.
- The derived Jujutsu commit ID was not made again, only its tree.
- Git's pairing rule was compared from knowledge of its source and with the hosted
  comparison, not with a new Git run.

---

_Reviewed: 2027-01-02T08:07:21Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: deep_
