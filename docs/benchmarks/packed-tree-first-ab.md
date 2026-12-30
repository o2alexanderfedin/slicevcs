# Packed tree metadata: first full-history experiment

Date: 2026-12-29 UTC. Candidate source revision `d82c52ed064dac130b77fa997683487628873419` (experimental, not merged). Same frozen public SliceFS history as [full-history benchmark](full-slicefs-history.md): 45,598 objects, 5,508 commits, 677 refs, 199 Gitlinks. Both fresh native stores passed all independent reference, canonical-tree, content and history checks, repeated reopen verification, synthetic Gitlink/executable fixture, and actual FUSE walk of root, v2.8.0, main and root again. Eleven unit tests passed.

## Measured outcome

| Metric | Legacy v1 | First per-tree SliceFS-chunk experiment |
| --- | ---: | ---: |
| Total allocated MiB | 304.71 | 386.36 |
| Total apparent MiB | 159.21 | 167.83 |
| SliceFS chunks/manifest storage allocated MiB | 159.88 | 334.14 |
| Legacy tree files allocated MiB | 95.20 | 0.00 |
| Tree index allocated MiB | 0.00 | 2.59 |
| Import and independent verification wall (s) | 41.48 | 56.98 |
| Reopen/verification wall (s) | 28.08 | 37.61 |
| Import peak RSS (KiB) | 186780 | 186732 |

Packed Git mirror allocation remains 58.83 MiB. The first experiment
eliminated per-tree file blocks but increased overall physical allocation by
81.65 MiB (+26.8%), apparent allocation by 8.62 MiB (+5.4%), import wall by
37.4%, and reopen verification wall by 33.9%. It is **rejected as an
optimization**. This is one ordered pair of runs on the same Intel Mac Pro
Linux x86_64 runner, not independent repeated timing statistics.

The additional 174.26 MiB in SliceFS chunk-pack allocation overwhelms
95.20 MiB freed in per-tree files. The candidate independently put each
small canonical tree payload through the chunk stream and synchronization
path. That is not multi-object packing. The measured component accounting
identifies where the space went; more fine-grained tracing would quantify
pack overhead separately from compression and codec bytes.

The Git pack contains 55,815,290 bytes of blob records, 2,365,088 bytes
of commit records, 1,914,016 bytes of tree records, 3,047 bytes of tag
records (ordinary object/index/other overhead measured in total mirror).
Many tree records use delta chains. SliceVCS's first candidate does not
use such inter-tree delta coding.

## Next candidate

Keep immutable file data in the existing SliceFS content store and
canonical native tree IDs unchanged; put multiple metadata objects
into one shared append-only arena with a checksummed offset/length
index and bounded decoding. Store data durably before publishing its
index record. This tests physical packing without changing VCS semantics
or taking on tree delta compression yet. Later consider compact codecs,
prefix sharing, segment-level compression, batched publication and
a remote/transaction-aware metadata store. Retain default v1 until
actual qualification demonstrates improvement; no automatic migration
or GC, and explicit crash/concurrency tests required before production.

See [raw normalized A/B summaries](packed-tree-first-ab-2026-12-29.json).
