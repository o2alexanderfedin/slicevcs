---
phase: 02-status-and-diff
source: 02-REVIEW.md
---

# Phase 2: what happened to each review finding

| Finding | Severity | Disposition | What was done |
| --- | --- | --- | --- |
| WR-01 | warning | fixed | `status` and `diff` get the renames from the trees of all parents, also for staged edits. `tests/writable_projection.sh` checks a merge before and after the save |
| WR-02 | warning | fixed | `diff` of one parent and a merge compares the two shown trees, also in an on-disk workspace. `tests/renames.sh` checks `-r 'P1..M'` and `--from`/`--to` |
| IN-01 | info | fixed | The document names the merge case. `tests/diff_reads.sh` has a merge that reads content |
| IN-02 | info | fixed | The document says which objects a read command can save |
| IN-03 | info | fixed | The counter counts symlink targets too, with a control in `tests/diff_reads.sh`. The first version of this control was too weak: it ran on a merge that reads content anyway. It now runs on a commit with one parent and expects 2 reads |
| IN-04 | info | fixed | The test fails if no `status` ran before the last write |
