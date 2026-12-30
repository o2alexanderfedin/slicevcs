# Product tranche 2: trusted local durability and projections

This integration preserves the exact reviewed parent heads:

| Contribution | Exact parent |
|---|---|
| Integrated foundations (#49) | `eec0d34a7987810cb018a644abbc11668e7c534c` |
| V2 policy-guarded signed proposals and durable checkpoint (#50/#53) | `3aac116d7e2fcb9790a414f1c670d4620adf21ec` |
| Shared-admission immutable pool readers and private file overlays (#52/#54) | `1c8d39070e4e7bd78ecc78737f47a71b724d7e7d` |
| Bounded writable FUSE callback implementation (#51) | `0371799cfe25d1827c01badf10384be0b87766ba` |

The common CLI includes the #49 pool, stage, retention and conditional
publication commands; adds independent shared-immutable mount and private
overlay commands; preserves the native GC/operation prune guard; and opts
in to writable projection FUSE with an explicit flag. The generic backend
continues to take exclusive pool admission. The specialized immutable
backend uses shared read admission and isolated scratch, preserving native
file readers' lifetime guards. The integrated backend keeps the legacy
ancestor sync used by writable projection staging and refuses even that
sync on an immutable backend.

## Qualification

Use the locked exact source revision and the pinned Jujutsu/SliceFS
dependencies; run all existing release, unit and #49 fixture gates.
The durable checkpoint test invokes real OpenSSH and independent processes:

```sh
cargo test --locked -p slicevcs --lib guarded_refs::durable::tests::cross_process_race_recovery_tombstone_and_crash_boundaries -- --nocapture
# expected: DURABLE_SIGNED_PROPOSAL_PASS
BIN=/absolute/path/to/exact/slicevcs WORKROOT=/isolated/scratch bash tests/product_tranche2.sh
# expected: POOLED_IMMUTABLE_FUSE_PASS, POOLED_OVERLAY_STAGE_PASS,
# WRITABLE_FUSE_CALLBACKS_PASS (both legacy and packed trees),
# PRODUCT_TRANCHE2_FUSE_PASS
```

The pooled overlay fixture already composes the shared immutable FUSE base
with two simultaneous private writers and verifies independent bytes and
unchanged base hashes, including after both writers and the mount exit.
The separate writable FUSE fixture exercises actual kernel callbacks and
commits staged edits in an exclusive projected workspace, including stale
handles, file creation/removal and preservation of prior revision bytes.
No FUSE work is skipped if the device is missing.

## Deliberate limits

The private shared-base overlay exposes local CLI staging and range reads;
it is not yet a writable FUSE mount, cannot publish changes, and is not a
full private Jujutsu working copy. Writable FUSE regular-file callbacks
use an ordinary exclusive backend, not shared pooled overlay admission.
Read-only pooled mounts deny direct metadata/chunk mutations, but the pool
is trusted-local, not a tenant security boundary. The durable signed proposal
checkpoint is not a Jujutsu bookmark or an authorized remote publisher.
Policy authority remains process-local; no distributed ACL durability,
cross-process ACL revocation proof, GC, remote sync or atomic signed-ref
plus Jujutsu publication claim. Follow individual design documents for
all format, crash-boundary, metadata and unsupported-operation details.
