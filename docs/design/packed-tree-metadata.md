# Shared binary tree metadata arena (experimental)

First per-tree SliceFS stream experiment was correct but regressed total
allocated 304.71 → 386.36 MiB and import+verify 41.48 → 56.98 s; see
[report](../benchmarks/packed-tree-first-ab.md). Second shared local
arena removed per-object chunk writes and reduced physical allocation
304.71 → 268.54 MiB, but JSON payload increased logical bytes and
import+verify 46.06 → 47.97 s; see companion tree-arena report.
Neither experimental version was released or merged.

## Third candidate: actual multi-object packing, compact encoding

`init-slice --packed-trees` and `import-git --packed-trees SOURCE DEST`
create fresh explicit version-4 stores (tree-arena-binary-v1). Legacy v1
default unchanged; prior unmerged experimental v2/v3, mixed, missing,
unknown components rejected. No automatic migration, GC or index repair.
File content remains in SliceFS chunks; commit/ref metadata unchanged.

- All nonempty metadata trees share a contiguous append-only local
  `packed-tree-data` arena. Compact versioned typed binary representation:
  canonical unsigned length-delimited names/count/copy IDs, fixed raw file
  IDs, subtree/symlink IDs and explicit opaque Gitlink ID lengths,
  type and executable bit tags. Require sorted unique valid components,
  bounded length/count, correct ID size and type, no trailing data.
  Recompute complete canonical Jujutsu BLAKE2b tree hash on read.
  No compression or delta coding yet. Original legacy trees/Gitlink
  extension remain unchanged.
- Versioned 96-byte index maps 64-byte native tree ID to 8-byte offset,
  8-byte length and a 16-byte checksum. Validate header, index checksum,
  range overflow, bounds, immutable duplicate and nonoverlap. Empty tree
  remains the legacy initializer's immutable file. No missing nonempty
  fallback.
- Shared index file lock serializes cross-process appends. Write and sync
  data before append/sync of its immutable mapping. Readers cache immutable
  mappings and reload incrementally. Unpublished data suffix is retained;
  no automatic truncation. Corrupt or torn index fails closed. Index
  limited to 1M entries, tree encoding 256 MiB/1M entries.
- Tests include all value types and copy IDs, corrupted/truncated/trailing
  and noncanonical encoding, canonical identity, cross-instance visibility,
  independent processes appending overlapping trees, orphan suffix
  preservation, truncated data and checksum/torn index rejection.
  Real power-loss fault injection, transaction batching, cross-host
  publication and retention remain separate gates. No production or
  distributed-storability claim.
  
## Qualification

Fresh v1 and v4, same frozen full Git mirror, 45,598 objects/5,508
commits/677 refs/199 Gitlinks, independent reopen and actual FUSE walks.
All prior foundation/testing and synthetic Gitlink fixture must pass.
Report physical/apparent bytes with arena/index/chunk/commit components,
import/verify wall and peak RSS. No claim until measured. If still
regression, remain opt-in/unreleased and redesign. Future: delta or
compression between similar subtrees, packed commits, segment lifecycle,
transaction-aware batching and shared metadata storage.
