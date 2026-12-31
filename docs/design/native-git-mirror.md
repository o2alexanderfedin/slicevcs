# Native-to-Git bridge: local first tranche (#71)
 
This is a draft local implementation toward the [mirror acceptance criteria](https://github.com/o2alexanderfedin/slicevcs/issues/71). It does not replace the qualified frozen-import export (`export-git --imported-history-only`), alter native object formats, or implement outbound Git transfer.

## Policy and command contract

Mirroring policy is **enabled by default**, but the unconfigured state is completely inert: no destination is inferred, no Git repository is created, no network is contacted and no data is sent. A destination must be deliberately configured. The policy is scoped to an independent native repository root, shared by its workspaces; explicit disable persists across restarts and does not delete existing data or configuration. The implementation in this tranche is manual local synchronization only; commit-triggered background synchronization is the next phase.

```sh
slicevcs mirror status
slicevcs mirror configure /existing/parent/disposable-mirror.git --bookmark release
slicevcs mirror sync
slicevcs mirror disable # explicit opt-out
slicevcs mirror enable
```

The path must be a local, new directory (or this command's own existing mirror of the same root and bookmark) **outside** the native workspace/control directory. Configuration does not create or sync the mirror. A configured but disabled root remains inert. The selected local bookmark must point at a non-working-copy commit in one published operation; conflicted/absent refs, the synthetic JJ root and unresolved commit trees are rejected. Nothing snapshots local dirt or follows unrelated native heads. No Git transport or remote credentials are accepted. Standard Git clients can clone the resulting local bare repository.

## Projection v1

- Full Git-representable contents of the selected published bookmark and its ordered parent DAG, including binary files, executable mode, symlinks and opaque gitlinks. Original imported ancestors are reconstructed from preserved raw objects and checked against native metadata, maintaining their original SHA-1s; unrelated imported branch objects and tag/ref names are not exported.
- New native object IDs map deterministically to actual Git blob, tree and commit objects. Blob payloads stream into Git; canonical raw tree order is UTF-8 filename bytes with the Git tree trailing-slash ordering rule; the synthetic root is omitted. Native author/committer timestamps use Git seconds plus explicit millisecond headers. The native commit ID header distinguishes native changes that would otherwise collapse to one Git identity. Native working-copy states, Jujutsu operations, rewrite/change IDs, and non-Git metadata are **not** preserved as complete native history. Signed new native commits and nonplaceholder copy metadata are refused, not silently converted. Unsafe names and unsupported paths fail closed.
- The persisted mapping records native commit/tree/file/symlink IDs and Git OIDs and is tied to the canonical native root path plus the selected bookmark. It is a derived cache in the trusted local boundary, not a portable backup or hostile-process security boundary. It deliberately does not import unrelated Git refs, generate source-only projections or move externally controlled repositories. Original imported signatures are preserved byte-for-byte in raw imported commit objects; newly synthesized native commits are not asserted to be Git-signed.
- Native tree and parent ID matches prune unchanged work; only new payloads are streamed. The current JSON map load/save is O(number of mapped IDs), and Git connectivity/ancestor checks may traverse Git metadata. Imported manifest validation is bounded by its explicit metadata limit. Initial conversion may be expensive; no throughput, disk, request-count or memory improvement is claimed without matched tests.

## Local effect ordering and recovery

The local policy lock serializes configuration and sync for a root. The Git directory is command-owned; unrelated existing paths are never adopted or overwritten. The map is durably replaced before the ref CAS and contains both the last completed OID and the pending OID; a resumed operation distinguishes an unexecuted CAS from a completed-but-unrecorded CAS. The ref CAS never forces a rewrite, requires the expected old OID and refuses unexpected divergence or a backwards native move. A changed source operation detected before publishing aborts and can be retried. The local trusted-file lock is not protection against arbitrary hostile edits, cloned native root metadata or an independently manipulated map. An interrupted initial directory reservation without the owned map is explicitly refused; use a fresh disposable path rather than auto-deleting unknown data. Native data/history is never deleted or rolled back on mirror failure.

## Tests and next work

`tests/git_native_mirror.sh` runs on a fresh real locked SliceVCS binary, in both legacy and packed-tree modes, alongside the existing independent frozen-import export fixture. It verifies default/disabled/unconfigured states, local configuration without publication, standard Git clone and checkout, binary/executable bytes, symlinks, delete/rename, unchanged-cache reuse, imported ancestor SHA-1 and unselected-object absence, divergence rejection, separate-root ownership, and interruption-state recovery. The hosted workflow uses synthetic/public inputs only and no private runner; keep the existing mounted and integrated release gates.

Remaining #71 work: more qualification for branching/merges, multiple refs/tag topology and policy-filter cache separation including source-only projection; stable repository identity and validated mapping recovery at scale, measurement and crash/durability testing; reusable notification/outbox driven by published operations (not working-copy edits); backoff/restart and status of pending/succeeded/error/diverged events. Add an actual disposable remote contract and scoped credentials only after explicit destination authorization. Verify GitHub Actions checks out the mapped SHA, rather than assuming a push or dispatch starts CI. No bidirectional sync and no production claim. A Git projection is not a substitute for native backups.
