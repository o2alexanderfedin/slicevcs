# Guarded signed-ref proposal boundary (V2)

This increment joins the #5/#14 local ACL engine and the #9 signed-ref
protocol on the integrated foundation. It is a **trusted-process candidate
proposal ledger**, not a completed VCS ref update, multi-tenant deployment or a
network listener. The existing local CLI and FUSE entry points do not invoke
it; they remain trusted-local mechanisms.

## Exact identity and policy binding

A trusted service constructs one `TenantAuthority` per stable tenant ID and
one `GuardedRef` per exact signed repository/root/namespace/ref. The
repository and root registry IDs are converted to canonical lowercase hex
for ACL matching. The grant maps a configured SSH actor and key fingerprint
to a typed human/service/agent principal. Server-side session context
supplies that same tenant, authenticated principal and policy generation;
never construct it directly from an untrusted request.

V2 uses the new `SliceVCS/ref-advertisement/v2\0` domain. Its canonical
signed bytes add a 32-byte nonzero tenant ID and big-endian nonzero policy
generation before the existing V1 fields. Both are included in the actual
SSH signature. The original V1 codec and signature-verification helper
remain available for the transport-neutral protocol, but the guarded
boundary **rejects V1** because it cannot cryptographically bind policy.
A caller cannot make an old signed proposal current by changing the epoch
(or the tenant) in the envelope.

`GuardedRef::accept` checks trusted session tenant/principal, decodes
bounded input, checks signed tenant, signed epoch and exact registered
scope (including namespace and ref name), then enters the current
policy's exact **Publish** operation. A Read, Write or Admin grant does
not suffice. Inside that guard, the checkpoint lock serializes
verification with its expected target and next sequence. The trusted SSH
backend verifies exact actor/fingerprint and key revocation constraints;
only success advances the in-memory checkpoint. All rejection paths
return the same external error; no denial mutates that checkpoint.

The policy read lock serializes acceptance against in-process policy
replacement. It currently spans the local SSH verification subprocess;
a production service needs resource bounds, timeout/cancellation, immutable
trust-config snapshots and a safe revocation/quiescence model. Remote
timing and metadata-disclosure guarantees are not established. The guard
must be instantiated only by a trusted registry; duplicate instances for
one scope would defeat sequence serialization. Initial policy and
checkpoint state must be authoritative, not client supplied or reset to
zero after restart.

## Remaining publication work

The existing #47 conditional local publication CAS uses Jujutsu operation
heads and validates an indexed native fast-forward. It neither persists a
signed-ref sequence/tombstone atomically with the operation nor has an
authoritative durable ACL epoch. Calling it after this guard would leave
a crash/retry/revocation window between two state transitions, so this
increment deliberately does **not** call it. A `ProposalReceipt` only
acknowledges local volatile candidate-sequence acceptance, never a durable
bookmark publication or target integrity.

Next integrate the authenticated scope and principal registry, policy
epoch, signed sequence/tombstone, validated target reachability and the
actual reference CAS into a single durable publication transaction, with
crash tests. Do not expose raw chunks or use this as an authorization
mechanism for read/list/mount. Retain explicit branch/ref/path authorization
and distributed revocation as separate gates.

## Tests

Tests exercise canonical hex ID mapping; relative trust path rejection;
missing Publish grant; cross-tenant/principal/repository/root/namespace
and ref rejection; V1 refusal; V2 strict decoding and truncation; real
ephemeral OpenSSH signatures on Unix; wrong trusted key; denial with
revocation; denial after regrant of a previously valid stale signature;
tampered signed generation; two racing signed proposals advancing exactly once; and replay rejection with unchanged
checkpoint on failure. Run with the normal locked SliceVCS tests on
the pinned dependencies. These tests were authored but not yet executed
in this draft; no actual deployment or publication claims.
