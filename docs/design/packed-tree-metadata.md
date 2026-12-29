# Packed tree metadata experiment (#2)

The first qualified SliceFS history import used 304.71 MiB allocated,
including 95.20 MiB for 24,008 independent tree objects versus 22.50 MiB
apparent. This is an opt-in stage toward compact durable metadata; commits
(and signing semantics), symlinks, operation history, ref state and import
raw metadata remain unchanged. No data is pruned. The previous result
is in [the benchmark](../benchmarks/full-slicefs-history.md).

## Format and invariants

`init-slice --packed-trees` and `import-git --packed-trees SOURCE DEST`
create a new version-2 SliceVCS format. Default creation remains version 1.
The reader recognizes both versions with strict marker validation; it
does not auto-upgrade existing repositories. An old binary rejects v2.

- Encode a complete immutable tree in a versioned typed representation
  (regular file IDs, executable/copy metadata, subtree IDs, symlink IDs
  and opaque external Gitlink IDs). The canonical native Jujutsu
  BLAKE2b tree ID remains unchanged. JSON is deliberately a first
  experimental codec; content payloads are written via SliceFS's
  existing stream/chunk/manifest storage and compression, not Git packs
  or a per-tree file. The canonical empty tree remains the legacy
  initializer's single immutable tree file.
- A compact fixed-record index maps the 64-byte native tree ID to the
  33-byte SliceFS content key, checksummed per record. Index format and
  payload format are versioned. The mapping is immutable; a conflicting
  mapping fails. Verify complete canonical hash on decoding. No missing
  nonempty tree silently falls back to legacy storage.
- Chunk store synchronization precedes index append and fsync. An index
  mapping is published durably before it can be referenced by a later
  commit. Cross-process file locks protect append/read of the index;
  process-local cached immutable entries can be reused. Reload missing
  entries incrementally under lock. Partial or corrupt index records fail
  closed on reopen; recovery of an otherwise valid partial tail is
  future work and must never discard durable referenced records. No
  automatic truncation or garbage collection.
- Existing legacy commit+ref publication semantics are retained; this
  stage is not a proof of complete commit durability, exactly-once
  cross-host operations or scalable indexing. The in-memory index is
  bounded to one million prototype entries, decoded tree max 256 MiB.
  Multi-writer storage behavior and crash/recovery must be qualified
  independently before production, then replace the in-memory index with
  an appropriate persistent lookup structure as workload scale demands.

## Qualification

Use a fresh v1 and v2 repository from the same frozen full Git mirror
and pinned runner configuration. Verify all 45,598 objects, 5,508 commits,
677 refs and 199 Gitlinks, including independent process reopen and real
FUSE snapshot checks. Compare total apparent and allocated bytes (including
index and SliceFS chunk metadata), write/verify wall time and RSS to the
qualified v1 baseline; do not subtract the unchanged commit files.
The synthetic fixture also changes a Gitlink, checks historical executable
bytes and actual projected directories. New index tests cover immutable
roundtrip, separate index instances observing append and rejecting a
torn tail. More concurrency, crash, checksum and no-downgrade
qualification required before making v2 the default.

Status: experimental candidate; no performance claim yet.

Allocation arithmetic guardrail: eliminating the entire 90.87 MiB rounding spread of the baseline tree+commit files would still leave about 213.84 MiB (3.63× the packed Git mirror), assuming unchanged remaining components and zero index cost. This is arithmetic, not a performance forecast. The next exact corpus harness records Git verify-pack object counts, packed record bytes and delta-depth histograms, plus native chunk store child allocation, so differences from Git delta compression and physical block allocation can be distinguished.
