# Metadata-only immutable revision diff (experimental)

Implements the first part of #4 (efficient tree differences) and #12
(machine-readable CLI). Native commits are identified by full canonical
commit IDs indexed in one published operation. Does not snapshot or
mutate the worktree, resolve divergence, or initiate checkout. The current
command is for a trusted local repository only: ACL integration and
multi-tenant disclosure protection remain separate requirements.

```sh
slicevcs diff-revisions FULL_BEFORE_ID FULL_AFTER_ID
```

Output JSON Lines, with header, zero or more deterministic depth-first
changes, and a terminal complete record. Consumers must require command
exit 0 AND the terminal record; partial output on error is not complete.
Change records identify added, removed, modified and type_changed paths,
kind and executable bit for regular files, same-kind change indicators
for content IDs and copy metadata. No raw object IDs are printed, no
symlink targets or file bytes are read. A rename is add+remove at this
stage; no inference, similarity scan, hardlink identity, arbitrary POSIX
mode/ACL diff, conflict resolution, path history or content patch.
Directory type transitions emit the directory path and all changed
descendants; normal modified directory paths are represented by their
changed descendant records.

Equal subtree IDs prune whole subtrees (even equal root needs zero tree
reads). For different directories the implementation merge-joins already
sorted metadata iterators, with bounded active depth (256) and limits
on tree requests (1M) and changed records (default 1M, configurable
`--max-changes`). Counters report logical Store::get_tree requests,
not cache misses or actual I/O; entries compared, equal subtrees pruned,
changes emitted, and zero file-payload reads by this code path. Very wide
directories still require their own decoded metadata; this is not a
claim of sublinear work inside one changed directory. Stable pagination,
bounded path filtering and quantified backend I/O/CPU/RSS are follow-up.

Qualification fixture `tests/metadata_diff.sh`: unchanged subtree with
4096 files, changed wide directory with 1024 entries, binary edit,
text edit, executable bit only, symlink, rename as add/remove, directory
add/delete/type transition, identical revisions, deterministic repeated
output and explicit limit/prefix failure. Dirty workspace and published
operation/commit identities must remain unchanged. Actual Mac Pro qualification passed.

## Measured qualification (2026-12-29)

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
