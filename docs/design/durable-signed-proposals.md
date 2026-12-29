# Durable signed-proposal checkpoint (Unix, local trusted disk)

This tranche follows #44, #47 and #50. It does not change a Jujutsu
bookmark, claim a published target, or enable network synchronization.
Jujutsu's concrete operation-head store adds a new head and removes the old
one; it cannot atomically commit an independent file, and its own update
has an intermediate divergent-head state. Publishing the proposal before or
after that update would introduce a crash window. No such two-phase publish
is attempted here.

The reusable `guarded_refs::durable::DurableGuardedRef` accepts authenticated
V2 signed proposals using the trusted session, exact scope, explicit
Publish ACL and signature checks of #50. A dedicated local slot is created
explicitly by trusted administration, with private directory permissions.
It has a stable lock inode and a single bounded checkpoint file containing
the exact accepted signed envelope, tenant, repository/root, namespace,
ref, actor, key, principal kind/ID, and accepted policy generation. No
process-local cached checkpoint is used for CAS. An empty slot exists only
after explicit initialization; a deleted target is a tombstone whose
sequence persists, not an empty slot. The stable lock serializes all
cooperating processes, including reads, verification, compare-and-set and
replacement. Each committed envelope is reauthenticated when loaded.
A freshly accepted transition must have exactly the next sequence and
previous target, and the current trusted policy generation must not be
below the persisted generation. This is a generation **floor**, not a
durable policy authority or proof that a different process did not revoke
access. #50's policy guard remains held through the operation within its
own process. A live shared ACL/trust authority must be designed before
production multi-process access is authorized.

Atomic replacement protocol on trusted local Unix disk: write bounded
record to new same-directory temporary file, sync file, rename over
checkpoint, sync directory, then return success. Explicit recovery reads
only the published record and syncs the directory under lock. No replay is
silently accepted; if the caller loses a response or rename succeeded but
sync failed, inspect the checkpoint. Orphan temporary files are not
promoted. A missing/truncated/invalid/identity-mismatched or unverifiable
record fails closed; initialization refuses an existing directory, including
a partially initialized directory. There is no automatic repair, rollback,
lock replacement, or sequence reset. Changed trust material that invalidates
the last signature requires administrative recovery; key rotation and
anti-rollback protection against a raw-storage administrator are not
implemented. Old copies, multiple directory aliases to different stores,
non-local filesystems, untrusted path ancestors and direct storage writes
are outside the supported contract. No guarantee is made against malicious
disk mutation/rollback, disk failure or filesystems that ignore fsync.

This is a checkpoint journal retaining the latest complete authenticated
proposal, not an append-only audit log; it intentionally does not retain
the entire proposal history. It is a proposal-state CAS only: commit target
closure, JJ reachability/fast-forward checks, atomic publication of the
checkpoint and target in a single repository visibility boundary, and live
cross-process policy persistence are subsequent work. The existing #47 CLI
is unchanged and must not be exposed as an authenticated publication path.

## Qualification

Run `cargo test -p slicevcs --lib guarded_refs::durable::tests::cross_process_race_recovery_tombstone_and_crash_boundaries -- --nocapture`
with the pinned dependencies and OpenSSH. The test creates actual Ed25519
keys and launches independent copies of the test executable with a common
slot. Two valid competing proposals at sequence one have exactly one winner;
replay fails; deletion persists sequence and policy floor; processes exit
before rename and after rename but before parent fsync, and the parent
recovers old/new checkpoint respectively. This is a process-exit fixture,
not a simulated power failure. It also verifies stale generation refusal,
corrupt-record refusal and no implicit initialization. Success produces
`DURABLE_SIGNED_PROPOSAL_PASS`. Run the whole existing library/CLI suite too.
