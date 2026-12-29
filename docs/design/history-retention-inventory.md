# Read-only native retention inventory

This is the first executable tranche of #3 (history-preserving retention), not
an enabled garbage collector. The current native v1 and packed-v4 tree stores
can retain all published ancestry and validate its payload reachability:

```sh
slicevcs retention-inventory > inventory.json
slicevcs retention-inventory --max-objects 1000000 --max-verified-bytes 4398046511104
```

Run from an authorized, trusted **local** native workspace, ideally with writers
quiescent. A successful result is deterministic JSON with schema
`slicevcs-retention-inventory-v1`, `complete: true` and **`gc_eligible:
false`**. It contains every observed operation-head ID, reachable operations and
views, commit IDs, tree IDs, file manifest IDs, symlink IDs, external Gitlinks,
and distinct SliceFS manifest/chunk object IDs. The typed ID limit counts each
namespace separately (e.g. a file manifest root also occurs in the SliceFS
object set). The byte limit counts verified unique leaf payload bytes, not
logical workspace bytes, allocated storage, or compressed S3 traffic. Both
limits fail the traversal rather than returning a partial "complete" result.

The walker uses the actual op store without `workspace_helper()`: there is no
working-copy snapshot, checkout, commit creation, operation reconciliation or
maintenance call. It walks all current heads, their operation ancestors and
historical views; includes both terms of conflicted references; follows parent
commits and the old/new commit IDs in rewrite maps (as well as legacy commit
predecessors); and traverses every conflict tree term. The simple backend's
content-derived metadata IDs and raw symlink hashes are verified, except for
its virtual root operation/view/commit IDs. Validated SliceFS manifests supply
the chunk graph; each distinct leaf is read with the ChunkStore's verified
object reader and all leaf length declarations are checked. External Gitlinks
are reported separately; neither their external repositories nor missing
external commit bodies are silently interpreted as native commits. Actual copy
history is not supported by the simple backend and fails closed.

The command requires the currently published heads, not `--at-op`; it checks
that the head set has not changed before emitting the inventory. Divergent
heads are walked together, without reconciliation. A missing/corrupted object,
unknown store/metadata format or limit failure produces a nonzero exit and no
complete inventory. An I/O failure while writing stdout can of course leave
partial JSON, so consumers must require valid JSON and the final complete
record.

## Pruning stays disabled

A critical boundary: the pinned Jujutsu `util gc` implementation calls
`repo.op_store().gc()` **before** `repo.store().backend().gc()`. Merely
returning Unsupported from the SliceFS backend is not enough to protect old
operation metadata. The native CLI dispatch hook blocks `util gc` and
`operation abandon` (including `op abandon`) before their handlers or
workspace snapshots execute. This is a fail-closed stopgap, not an
authorization or audit subsystem. Ordinary Jujutsu operations, commits and
read-only commands continue through upstream dispatch.

## Remaining before any deletion

- A head-set equality check is not a publication fence and cannot exclude
  ABA races, unpublished writers, independent databases, or stale clients.
- Detached and active readers/mount generations, operation history pruned by
  older tools, interrupted publication, imported raw Git sidecar content,
  shared-pool roots, explicit legal retention, remote leases, backups, and
  off-store cache eviction are outside this diagnostic's reachability
  authority. No object absent from this report is classified as disposable.
- No production GC policy, cache eviction command, root pin API, or migration
  has been enabled. Separate authenticated, coordinated root publication and
  lifetime/lease protocols are required before sweep can be designed.
- Opening a normal native workspace may perform the backend's usual open and
  recovery bookkeeping; this audit itself does not deliberately modify
  history, content or refs. It is not an offline forensic image reader.
- The unique-ID limit bounds retained inventory, not the total number of
  references visited. The implementation is intentionally single-process and
  not optimized for million-object production stores.

The fixture `tests/retention_inventory.sh` is a no-FUSE integration test:
create A/B/C, remove files referenced only in A, generate sibling operations,
verify both native formats, repeat the report, check that maintenance refuses
without publishing changes, introduce a parseable incorrect older symlink and
a missing old commit, restore both, and check exact inventory and stored
metadata/pack content again. It also imports an external Gitlink and checks that
it remains separate from native history. Run on the approved Mac Pro runner
with the locked binary, `BIN`, and a fresh `WORKROOT`. At submission this
fixture and Rust unit tests are not yet compiler/execution-qualified; do not
interpret this design or PR as passing tests.
