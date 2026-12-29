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

The archive is an uncompressed container around already packed/compressed Git objects. Canonical uncompressed object payload is a distinct measure. Neither is equivalent to a materialized filesystem; do not compare these denominators interchangeably. Native import measurements are reported below.

## Import invariants

- Accept a complete frozen local bare SHA-1 Git mirror, refuse shallow and unreadable inputs. Enumerate all advertised refs, not only branch tips. Record originals exactly, including annotated tags and non-branch refs.
- Read each unique Git object using one batch stream, bounded file transfer directly into SliceFS; never check out each revision. Map exact original Git OIDs to native object/revision identities. Preserve raw commit/tree/tag objects in a separate indexed, bounded metadata stream for lossless future export, while storing blob bytes only through SliceFS. The bytes of original signatures are preserved separately; a native commit is not the original signed Git commit.
- Translate trees with explicit modes, executability, symlinks and Git links, and materialize parent-first commits preserving ordered merge edges and exact authorship and committer timestamps. Fail explicitly on unrepresentable data, never silently omit paths or refs. Branches and commit tags have native names, other refs and tag targets retain exact identity in the map. Fail on any source mutation. Publish native history in a single operation on a fresh destination only. GC stays disabled.
- Independently verify every unique blob's bytes via native API, all tree mappings and modes, commit DAG and original metadata bytes, and all captured refs. Verify representative historical views using read-only FUSE. Record actual allocated bytes including all indexes, native metadata, mapping, raw nonblob metadata and chunks, and elapsed wall time, CPU/RSS, plus import throughput. Do not omit metadata overhead from comparison.
- Test generated/compiled binaries in an additional workspace fixture, including ignored build output explicitly; change/build/commit again, verify historical executable bytes, mode and output. Distinguish exact state restoration from rebuilding reproducibly; do not include secrets or cache directories by accident. Separate augmented workload from source-history-only comparison.

Initial parser handles SHA-1 batch payloads, ordered parents, binary tree identifiers and bounds the read to the declared object length. The candidate's actual native conversion and independent verification passed; the command is not in v0.1.0.

## Gitlink compatibility

The first full-corpus run reached the actual native importer after all seven unit tests passed. It exposed the pinned SimpleBackend's deliberate panic on `TreeValue::GitSubmodule`. This candidate extends only gitlink-bearing tree serialization, preserving the original opaque external Git commit ID (not pretending it is a local native commit). Normal tree encoding and canonical Jujutsu tree identities remain unchanged. Extended trees carry a versioned marker and verify their content hash when read; prior pre-alpha binaries cannot read that extension. The native verifier compares the original full tree and Gitlink IDs against the imported tree. The read-only FUSE projection represents an uninitialized submodule as an empty directory, not as the contents of another repository. External submodule histories are not part of the captured parent mirror and are not fetched. The revised fixture changes an opaque Gitlink ID between revisions and verifies native history and the two projected empty directories. A real full-corpus rerun is required before asserting migration success or reporting storage/timing results.

## Qualified native full-history result (2026-12-29 UTC)

Exact implementation commit `d4f0695b45e71d337fc0e4e942b32270c2634509`,
locked optimized build on Linux x86_64 on the same Mac Pro runner class,
with pinned SliceFS and Jujutsu revisions. Eight unit tests passed. The
corrected synthetic Gitlink fixture passed twice through the native
verifier, including four Gitlink entries, a historical executable and
actual FUSE root switch. The full corpus then passed both the in-import
verification and independent reopening verification:
**45,598 objects, 16,067 blobs (558,937,723 payload bytes),
24,008 trees, 5,508 commits, 677 refs, 199 Gitlink entries** (across
unique tree objects). Original nonblob metadata bytes (18,107,529) and ordered
commit ancestry are checked byte-for-byte against the frozen mirror.
The original Gitlink target commits in external repositories are not
included in this mirror. No partial or failed import is counted.

### Total footprint

| Representation | Bytes | MiB |
| --- | ---: | ---: |
| Git mirror, allocated | 61,689,856 | 58.83 |
| Git mirror, apparent | 61,627,430 | 58.77 |
| Uncompressed tar of packed mirror | 61,655,040 | 58.80 |
| Unique canonical uncompressed Git objects | 577,493,838 | 550.74 |
| SliceVCS repository, allocated | 319,508,480 | 304.71 |
| SliceVCS repository, apparent | 166,939,492 | 159.21 |

The actual SliceVCS allocated footprint is **5.18×** the Git mirror.
Its apparent footprint is 2.71× the Git apparent footprint, or
28.9% of the raw canonical Git object bytes. The latter is not a win
against compressed Git storage. Compare allocated-to-allocated and
apparent-to-apparent for real storage costs. Native storage includes
all data, metadata, indexes, refs, operation state and original Git
mapping needed for the tested repository. These are first single-run
measurements on the filesystem provided to the isolated container,
not a universal compression or speed claim.

| Component | Allocated bytes | Apparent bytes |
| --- | ---: | ---: |
| Native SliceFS chunks/manifests | 167,649,280 | 110,446,005 |
| Native trees | 99,827,712 | 23,593,551 |
| Native commits | 22,564,864 | 3,515,173 |
| Git import map + original metadata | 28,737,536 | 28,735,317 |
| Total store incl small markers/dirs | 318,787,584 | 166,290,141 |
| Entire repository | 319,508,480 | 166,939,492 |

Empty legacy file store confirms no duplicate blob payloads in the interim
SimpleBackend. The ~95.2 MiB allocated for trees and ~21.5 MiB for commits,
against 22.5 and 3.35 MiB apparent respectively, show substantial small-object
filesystem allocation overhead. Replacing interim per-object metadata with
a packed/indexed native durable representation is a measured optimization
target. Also quantify pack/chunk overhead and import map compaction; do
not discard raw metadata, change tree identities or delete retained history
to improve a benchmark.

### Timing and mounted verification

| Operation | Measured |
| --- | ---: |
| Native write/history publication (internal) | 15.679 s |
| In-import verifier (internal) | 14.705 s |
| Import command including verifier, wall | 36.64 s |
| Import peak RSS | 187,696 KiB |
| Independent reopen verifier (internal) | 13.490 s |
| Reopen verification command, wall | 24.42 s |
| Reopen verification peak RSS | 187,572 KiB |

The original Git mirror capture took 7.45 s and the tar creation 0.038 s;
those are distinct operations, not apples-to-apples timing against import
plus verification. Import works on the local frozen mirror, excluding
download and release build. No claim is made about large-repo clone,
incremental transfer or projected workspace startup based on these timings.

Actual read-only FUSE root → v2.8.0 → frozen main → root, all ordinary
paths compared against independent Git tree metadata, every regular/symlink
blob rehashed, executable mode checked:

| Snapshot | Files (incl symlinks) | Directories | Logical bytes | Complete verification time |
| --- | ---: | ---: | ---: | ---: |
| Initial root | 1 | 1 | 3,206 | 0.0081 s |
| v2.8.0 | 3,697 | 374 | 51,808,757 | 4.4244 s |
| Frozen main | 3,718 | 376 | 52,212,910 | 4.4854 s |
| Initial root again | 1 | 1 | 3,206 | 0.0104 s |

These four selected roots contain no Gitlinks (the separate synthetic
fixture actually mounts them; the full native verifier checks every
Gitlink-bearing tree). Times are complete manifest traversal/read/hash,
not isolated root-switch latencies. This was one exact corpus run, not
balanced repeated performance qualification. The augmented real
source+build script+compiled-output workload and multi-root pool remain
separate planned experiments.

[Sanitized exact measurements](full-slicefs-history-2026-12-29.json)
and [full-corpus test harness](../../tests/git_import_corpus.sh).
Build and verify with the repository-pinned sibling sources and Cargo.lock,
then run the harness in Linux with actual FUSE support using a frozen
mirror archive and its associated baseline JSON and refs file. The exact
archive SHA and counts are asserted before importing. The test checks
actual mount identity and independently verifies bytes through the mount.
Private runner paths and credentials are not included.
