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
| `file_payload_reads` | How many times the command opened file content. It is counted, and it is `0`. See [Measured content reads](#measured-content-reads) |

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
- `status`, `diff` and `log` show a merge against all its parents. They pair
  only paths that are added or removed against every parent. The same rule is
  used for staged edits on a merge. `diff` between one parent and the merge
  compares two trees, so it can show a rename that the merge alone does not.
- `diff -r` with several heads or unrelated parents shows no renames.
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

`tests/diff_reads.sh` counts content reads (see below).
`tests/path_history.sh` checks the lists of [Path history](#path-history),
for plain and packed trees.

## Measured content reads

Commit `b34cba42222088d5e8ef71a87b4a315b9c8d9cc9`,
[hosted run 53273467734](https://github.com/o2alexanderfedin/slicevcs/actions/runs/53273467734):
optimized build, GitHub-hosted Ubuntu 24.04, plain trees, synthetic data.

The repository has one folder with 10000 files of equal bytes and a chain of
200 folders inside each other. Revision A is the start. B changes one file in
the root. C has the same tree as B. D changes one file in the wide folder and
one at the bottom of the chain. E, the working copy after D, moves one file.

| Case | Command | Tree reads | Content reads |
|------|---------|-----------:|--------------:|
| The same revision | `diff-revisions A A` | 0 | 0 |
| Two commits with the same tree | `diff-revisions B C` | 0 | 0 |
| One root file changed, both large folders equal | `diff-revisions A B` | 2 | 0 |
| A change in the wide folder and at the bottom of the chain | `diff-revisions B D` | 404 | 0 |
| Clean working copy with one parent | `status` | not measured | 0 |
| Two commits with the same tree | `diff --from B --to C` | not measured | 0 |
| One moved file | `status` | not measured | 0 |
| One moved file | `diff --summary` | not measured | 0 |
| Positive control: one changed file | `diff --git --from A --to B` | not measured | 2 |
| Positive control: one changed symlink, one parent | `diff --git` | not measured | 2 |
| Clean merge, both parents changed one small file | `status` | not measured | 9 |

`diff-revisions A B` skipped 2 equal subtrees. `diff-revisions B D` compared
10204 entries and found both changes. The positive control shows that the
counter works: a command that shows the old and the new content opens both.

If `@` is a merge and its parents changed the same file, `status` and `diff`
read that file to join the parents, also when nothing else changed. `log PATH`
does so for each such merge.

What is counted: each time the SliceVCS backend opens the content of a file or
reads the target of a symlink.
It is not a count of bytes. Not counted:

- physical disk reads, and reads from a cache;
- tree reads, except where the table gives them;
- the files on disk that a working-copy snapshot reads;
- the reads of `project-read` and of a mounted projection, which do not go
  through this part of the backend.

To check this, set `SLICEVCS_REPORT_CONTENT_READS=1`. A command then prints
`slicevcs: content_reads=N` to stderr. This is a test aid. Without the
variable, no command prints this line.

These numbers say nothing about speed.

## Path history

`slicevcs log PATH` lists the commits that changed a path.
`slicevcs log -r 'files("PATH")'` gives the same commits. A folder path lists
the changes of every file below it.

A commit is listed when the path in it differs from the path in the joined
tree of its parents.

| Listed | Not listed |
|--------|------------|
| An edit of a text or binary file | A commit that changed other files only |
| A change of the executable bit | An empty commit |
| The commit that added the path | A merge that only joins its parents |
| The commit that removed it, also when the file is gone | |
| A merge that changes the path itself | |
| A commit that a rebase made conflicted on the path | |

History does not follow renames
([#101](https://github.com/o2alexanderfedin/slicevcs/issues/101)). The list
of the old path ends at the rename commit. The list of the new path starts at
it, and `log --summary NEW` shows that commit as `R {old => new}`.

`log` saves staged edits in a writable projection, as every command does
except `status` and `diff` (`tests/contract_interrupted_rebase.sh` relies on
this for `log -r @`). If a parent is conflicted on the path, `log PATH` can
read file content to compare (read in the code, not measured).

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
