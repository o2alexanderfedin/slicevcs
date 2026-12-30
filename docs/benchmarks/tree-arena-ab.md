# Shared tree metadata arena (second full-history experiment)

2026-12-29 UTC. Tested candidate `e1314309a51743e81f2d372ed274319ac991f4a9`
(version-3 opt-in, not released), replacing independent per-tree chunk
writes with a single append-only metadata data file and durable index.
Same frozen SliceFS history: 45,598 objects, 5,508 commits, 677 refs,
199 Gitlink entries. All 12 unit tests, synthetic Gitlink fixture, exact
native object/reference/metadata verification twice and actual FUSE
snapshot walks passed for both storage modes.

| Metric | Legacy v1 | Shared arena with JSON encoding |
| --- | ---: | ---: |
| Allocated total (MiB) | 304.71 | 268.54 |
| Apparent total (MiB) | 159.21 | 195.74 |
| Tree metadata allocated (MiB) | 95.20 | 56.84 data + 2.20 index |
| SliceFS chunk/manifest allocation (MiB) | 159.88 | 159.88 |
| Import+verify wall (s) | 46.06 | 47.97 |
| Reopen verification wall (s) | 33.66 | 34.78 |
| Import peak RSS (KiB) | 186832 | 186804 |

Physical allocation improves 36.16 MiB (11.9%); apparent bytes increase
36.53 MiB (22.9%) from verbose tree payload encoding. Import+verify
wall increases 4.1% and reopen wall 3.3%, from one same-run ordered
pair, not repeated timing statistics. Packed Git mirror remains 58.83
MiB allocated; native arena remains 4.56× larger. Do not conflate this
improvement with beating Git or demonstrated durability parity. The
first per-tree stream variant [was worse](packed-tree-first-ab.md).

The shared arena removes the per-object SliceFS pack overhead without
changing file content storage, canonical IDs or reference graph. Next
use a compact typed binary tree encoding (raw object IDs, length-delimited
names/copy IDs, explicit kind/executable bits), preserve complete native
canonical hash verification and fail closed on bad lengths/types/order.
Future segment-level compression/deltas, packed commits and transaction
batching require separate qualification. Keep legacy v1 default and
do not publish an experimental format without actual correctness and
performance gates.

[Raw measured component data](tree-arena-ab-2026-12-29.json).
