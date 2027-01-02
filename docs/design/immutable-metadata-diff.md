# Metadata-only immutable revision diff (experimental)

Implements parts of #4 (efficient tree differences) and #12
(machine-readable CLI). Native commits are identified by full canonical
commit IDs indexed in one published operation. The command does not
snapshot or change the worktree, resolve divergence, or start a checkout.
It is for a trusted local repository only: ACL integration and
multi-tenant disclosure protection remain separate requirements.

```sh
slicevcs diff-revisions FULL_BEFORE_ID FULL_AFTER_ID [--max-changes N]
```

## Output: `slicevcs-metadata-diff-v2`

The output is JSON Lines: one header record, zero or more change records,
and one complete record. The format before it, `v1`, was removed. There is
no option to get it.

A reader must:

- require exit code 0 and the complete record;
- ignore object keys that it does not know, because later versions may add
  keys.

Header record:

| Key | Value |
|-----|-------|
| `record` | `"header"` |
| `format` | `"slicevcs-metadata-diff-v2"` |
| `trusted_local_only` | `true` |

Change record:

| Key | Value |
|-----|-------|
| `record` | `"change"` |
| `path` | Path from the repository root, with `/`. For a rename, the new path |
| `old_path` | The old path. Only in a rename record |
| `change` | `"added"`, `"removed"`, `"modified"`, `"type_changed"` or `"renamed"` |
| `before`, `after` | `null` if there is nothing at that side. Else `kind`: `"file"`, `"symlink"`, `"directory"` or `"gitlink"`. A file also has `executable` |
| `content_changed` | Whether the content ID differs, if both sides are files, both symlinks or both gitlinks. Else `null`. `false` for a rename |
| `executable_changed` | Whether the executable bit differs, if both sides are files. Else `null` |
| `copy_metadata_changed` | Whether the saved copy ID differs, if both sides are files. Else `null` |

Complete record:

| Key | Value |
|-----|-------|
| `record` | `"complete"` |
| `counts.tree_reads` | Trees requested from the store. Not cache misses or actual I/O |
| `counts.entries_compared` | Folder entries compared |
| `counts.equal_subtrees_skipped` | Subtrees that were equal and not read |
| `counts.changes` | Number of change records |
| `file_payload_reads` | `0`. This code reads no file content. The value is fixed, not measured |

No raw object ID, symlink target or file byte is printed.

An added or removed folder has its own record, and each entry below it has
one too. A folder that changed inside only has no record. A change between
file and folder at one path is one `type_changed` record. If a rename uses
the file side of such a change, the folder side is its own `added` or
`removed` record.

Records are in byte order of `path`. If a removed folder and a file record
have the same path, the removal is first. The same two revisions give the
same bytes.

## Limits and exit code

`--max-changes` is the largest number of change records, from 1 to
1,000,000 (default 1,000,000). A rename is one record. There are also
limits on folder depth (256) and tree requests (1,000,000). All changes are
in memory before the first record is printed. If a limit is passed, the
command prints nothing to stdout and its exit code is not 0. It does the
same for other errors, such as an ID that is not full, or a conflicted
commit. There is no pagination.

Equal subtree IDs prune whole subtrees; equal roots need no tree read. A
wide changed folder still has to be read and compared as a whole.

## Renames

A file or symlink that moved without a content change is one rename. The
rule is the one that Git uses:

1. Take the added paths in byte order of the full path.
2. Each takes an unused removed path of the same kind with the same
   content: the first with the same file name, else the first in path order.
3. Each removed path is used once. The rest stay added or removed.

The executable bit may differ; the record shows it. A file that a folder
replaces counts as removed. A copy whose source stays, or whose source
changed, is no rename. Empty files are not paired. Changed files are not
paired. Folders and gitlinks are not paired. Git's limit of 100 candidates
is not copied.

The rule is the same in `status`, `diff`, `log` and `diff-revisions`. It is
computed from content IDs on each read. Nothing is saved, and no file
content is read. Phase 3 (merge) will use the same rule.

Known limits:

- A conflicted commit shows an add and a removal in `status`, `diff` and
  `log`. `diff-revisions` refuses it.
- `diff --from PARENT --to MERGE` can show an add and a removal where Git
  shows a rename. `diff-revisions` compares the two trees and shows the
  rename.
- `status`, `diff` and `log` show a merge against all its parents. They pair
  only paths that are added or removed against every parent. `diff -r` with
  several heads or unrelated parents shows no renames.
- A tree past a limit shows adds and removals in `status`, `diff` and `log`.
  `diff-revisions` fails.

## Checks

`tests/metadata_diff.sh` uses a folder of 4096 unchanged files, a changed
folder of 1024 entries, binary and text edits, the executable bit alone, a
symlink, a rename, added and removed folders, a type change, equal
revisions, a repeated run and a passed limit. The dirty file in the
workspace and the published operations and commits must not change.

The same script then compares `diff-revisions`, `diff` and `status` with
`git diff -M100% --no-rename-empty` on the same files, in both directions.

## Measured qualification (2026-12-29)

History: this run measured the format before `v2`, where a rename was an
add and a removal.

Exact implementation commit `f25aa5b7f8dc9bd7df13512e3d405b7754d4bc59`, locked optimized release build, Linux nested container on the Mac Pro self-hosted runner. Eight Rust unit tests and actual foundation/fixed-revision FUSE checks passed; the metadata fixture passed independently.

| Measure | Result |
|---|---:|
| Changed paths recorded | 13 |
| Logical tree requests | 7 |
| Directory entries compared | 1,038 |
| Equal subtrees pruned | 1 (4,096 files) |
| File payload reads by diff path | 0 |
| Identical root: logical tree requests | 0 |
| Single process elapsed time | 0.01 s (timer resolution) |
| Peak process RSS | 21,460 KiB |

Exact paths, kinds, mode-only and content edits, repeat output, incomplete-output limits, full-ID validation and preservation of dirty files and published operation/commit hashes passed. This is a single synthetic local fixture, not a Git speed comparison or physical storage I/O measurement. The changed wide directory still requires scanning its entries. Path history, arbitrary POSIX metadata, ACL and distributed operation are not implemented by this command.
