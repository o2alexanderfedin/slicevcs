# Compact binary tree arena: full-history A/B (experimental)

December 29, 2026; exact implementation `8fba09f7f44c41ce4fe481c23dff2f822d09be44`; same frozen SliceFS Git mirror, locked optimized release build on Mac Pro Linux self-hosted runner. Both arms imported and independently verified every reachable object: 45,598 objects, 5,508 commits, 677 refs, and 199 Gitlinks; four actual FUSE snapshots per arm. Fifteen unit tests including separate-process concurrent appends, corruption and truncated-record rejection passed.

| Metric | Legacy v1 | Compact arena v4 |
|---|---:|---:|
| Total allocated MiB | 304.71 | 232.50 |
| Total apparent MiB | 159.21 | 159.69 |
| Tree files / arena+index allocated MiB | 95.20 | 22.99 |
| Chunk pack allocated MiB | 159.88 | 159.88 |
| Import + independent verification wall s | 39.27 | 40.18 |
| Reopen + verification wall s | 26.72 | 29.19 |
| Peak import RSS KiB | 186776 | 186864 |

Allocated store decreased 23.7%; tree metadata allocation decreased 75.8%. Apparent bytes are nearly flat (+0.3%). Import wall +2.3%, reopen +9.2% in this single A/B; no latency-equivalence claim. Previous JSON arena was 268.54 MiB allocated on the same frozen corpus. Git packed mirror remains 58.83 MiB, roughly one quarter of native allocation; its delta-compression advantage on source revisions is distinct from file/chunk deduplication. Full object-level and genuine mounted correctness passed. See [raw normalized measurements](binary-tree-arena-ab-2026-12-29.json).

This is an opt-in local prototype, not a new default, migration, or power-loss durability qualification. Existing v1 stays supported; GC remains disabled to preserve history; permissions, distributed access and retained-history GC remain separate. No production availability claim. The combined development branch was subsequently requalified in both formats as described below.


## Combined development qualification

Exact combined source `e4ed67954ca40a58d759eda5914c2caf9364ec79` passed 15 unit tests, both full history imports and independent reopen verifications, eight genuine historical FUSE snapshots, metadata diff and complete offline A/B/A whole-workspace replay in both legacy and binary modes. Git baseline captures were independently byte-compared with fixture source before replay. The previous combined attempt found a Git replay mismatch on the B revision; distinguishing the four modified fixture file mtimes and verifying captured Git object bytes corrected the harness. This does not establish a general Git defect or independently prove the earlier cause.

| Metric | Legacy v1 | Compact arena v4 |
|---|---:|---:|
| Allocated MiB | 304.71 | 232.50 |
| Apparent MiB | 159.21 | 159.69 |
| Import + verify wall s | 43.27 | 35.33 |
| Reopen + verify wall s | 27.28 | 23.10 |

The second measured pair reproduces the 23.7% allocation reduction exactly and improves both wall timings in this run, whereas the first pair had slight timing regressions. It is not a statistically robust speed comparison; leave legacy v1 the default. Raw normalized [combined results](binary-tree-arena-combined-2026-12-29.json).
