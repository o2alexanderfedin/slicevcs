# Full-history Git import benchmark (issue #26)

## Captured baseline

The first source corpus is a frozen full mirror of the public SliceFS repository, main at `d16bac137258a06c3061d5f57f6c6a02377b2dc8`. The mirror was checked with Git fsck and ref equality before and after measurement. The baseline was measured on the same Linux runner used for SliceVCS qualification.

| Statistic | Measured |
|---|---:|
| Reachable commits | 5,508 |
| Merge commits | 965 |
| Branch refs | 64 |
| Tag refs | 15 |
| Other refs | 598 |
| All captured refs | 677 |
| Unique Git objects | 45,598 |
| Packed mirror allocated bytes | 61,689,856 |
| Uncompressed tar of packed mirror bytes | 61,655,040 |
| Unique canonical uncompressed Git payload bytes | 577,493,838 |
| Default revision source tree tar bytes | 55,336,960 |
| Full mirror clone elapsed | 7.45 s |
| Tar creation elapsed | 0.038 s |

The archive is an uncompressed container around already packed/compressed Git objects. Canonical uncompressed object payload is a distinct measure. Neither is equivalent to a materialized filesystem; do not compare these denominators interchangeably. Native import numbers are pending.

## Import invariants

- Accept a complete frozen local bare SHA-1 Git mirror, refuse shallow and unreadable inputs. Enumerate all advertised refs, not only branch tips. Record originals exactly, including annotated tags and non-branch refs.
- Read each unique Git object using one batch stream, bounded file transfer directly into SliceFS; never check out each revision. Map exact original Git OIDs to native object/revision identities. Preserve raw commit/tree/tag objects in a separate indexed, bounded metadata stream for lossless future export, while storing blob bytes only through SliceFS. The bytes of original signatures are preserved separately; a native commit is not the original signed Git commit.
- Translate trees with explicit modes, executability, symlinks and Git links, and materialize parent-first commits preserving ordered merge edges and exact authorship and committer timestamps. Fail explicitly on unrepresentable data, never silently omit paths or refs. Branches and commit tags have native names, other refs and tag targets retain exact identity in the map. Fail on any source mutation. Publish native history in a single operation on a fresh destination only. GC stays disabled.
- Independently verify every unique blob's bytes via native API, all tree mappings and modes, commit DAG and original metadata bytes, and all captured refs. Verify representative historical views using read-only FUSE. Record actual allocated bytes including all indexes, native metadata, mapping, raw nonblob metadata and chunks, and elapsed wall time, CPU/RSS, plus import throughput. Do not omit metadata overhead from comparison.
- Test generated/compiled binaries in an additional workspace fixture, including ignored build output explicitly; change/build/commit again, verify historical executable bytes, mode and output. Distinguish exact state restoration from rebuilding reproducibly; do not include secrets or cache directories by accident. Separate augmented workload from source-history-only comparison.

Initial parser handles SHA-1 batch payloads, ordered parents, binary tree identifiers and bounds the read to the declared object length. Native conversion and complete independent verification are pending; the experiment is not a shipped import command.

## Gitlink compatibility

The first full-corpus run reached the actual native importer after all seven unit tests passed. It exposed the pinned SimpleBackend's deliberate panic on `TreeValue::GitSubmodule`. This candidate extends only gitlink-bearing tree serialization, preserving the original opaque external Git commit ID (not pretending it is a local native commit). Normal tree encoding and canonical Jujutsu tree identities remain unchanged. Extended trees carry a versioned marker and verify their content hash when read; prior pre-alpha binaries cannot read that extension. The native verifier compares the original full tree and Gitlink IDs against the imported tree. The read-only FUSE projection represents an uninitialized submodule as an empty directory, not as the contents of another repository. External submodule histories are not part of the captured parent mirror and are not fetched. The revised fixture changes an opaque Gitlink ID between revisions and verifies native history and the two projected empty directories. A real full-corpus rerun is required before asserting migration success or reporting storage/timing results.
