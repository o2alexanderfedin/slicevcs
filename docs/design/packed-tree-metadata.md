# Shared tree metadata arena (experimental)

The first per-tree SliceFS stream experiment was correct but failed the
full-history A/B performance gate: total native allocated 304.71 → 386.36
MiB; import plus verify 41.48 → 56.98 s. Per-tree chunk writes increased
pack allocation 159.88 → 334.14 MiB even though legacy tree files shrank
95.20 → 0 MiB. See the measured report in the companion documentation
change. That version-2 candidate is not released and must not be used.

## Second candidate: actual multi-object packing

`init-slice --packed-trees` and `import-git --packed-trees SOURCE DEST`
create a fresh explicit version-3 store (metadata tree-arena-v1). The
default legacy v1 remains unchanged. Version 2 is rejected, as are mixed,
missing and unknown components. No implicit migration, index rebuilding
or GC. File data remains in SliceFS content chunks; the native metadata
store alone is changed. Commit/signature and ref metadata is untouched.

* All nonempty trees share one append-only, contiguous local
  `packed-tree-data` file. The existing typed canonical codec preserves
  exact native tree IDs, file modes, copy IDs, subtrees, symlinks and
  opaque external Gitlinks. Each payload is currently uncompressed;
  this stage measures actual shared physical allocation independently
  of delta or compression improvements.
* A fixed 96-byte index entry holds the 64-byte native ID, 8-byte
  offset, 8-byte length, and 16-byte checksum. Both files have distinct
  versioned magic. Check bounds and arithmetic overflow, overlapping
  mappings, immutable duplicate IDs, header, index checksum and exact
  canonical ID upon read. A canonical empty tree retains the original
  legacy initializer file. No missing nonempty fallback.
* An exclusive cross-process index lock serializes append. Write/sync
  data before append/sync the immutable index record. Readers cache
  immutable entries and incrementally reload under a shared lock.
  Interrupted data append may leave an unreachable suffix; appends
  preserve it rather than reclaiming it. An interrupted or corrupt
  index record fails closed on reopen; no automatic truncation or
  destructive recovery. Index and data files are not replaced.
* Index limited to 1M entries and individual encoded tree to 256 MiB
  in this prototype. This is local disk metadata, not a distributed
  transaction protocol. The format cannot be advertised as production
  until true multi-process contention, power-loss/fault injection,
  retention and recovery are demonstrated. Performance may require
  batching fsync under a transaction, but correctness is unchanged
  until that protocol is separately implemented and qualified.

## Qualification

Fresh v1 and v3 from the same frozen full history: all 45,598 objects,
5,508 commits, 677 refs and 199 Gitlinks, complete native and original
metadata verification, independent reopen, genuine FUSE checks and
unchanged history identities. Report total physical and apparent
allocation, arena/index/commit/chunk components, wall time and peak RSS.
Existing actual FUSE fixtures and synthetic changing Gitlinks are
mandatory. Tests cover cross-instance append visibility, range bounds,
checksum/torn index rejection, orphan data suffix retention and
truncated data rejection. Additional crash/concurrency testing required.

No performance claim until actual A/B. If this fails the storage and
runtime gates, retain v1 and redesign. Next potential stages are compact
binary codec, per-segment compression/deltas, packed commits and
transaction-aware shared metadata storage.
