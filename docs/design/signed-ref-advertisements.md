# Authenticated ref advertisements, protocol v1

First implementation milestone for #9 and #8. This is a transport-neutral
building block, **not** a deployed remote service or complete access control.

## Why a separate signature envelope?

A repository can extend independently into several logical roots or
namespace-scoped refs. A hash alone identifies data; it does not authorize
access, publication, or existence checks. The signature must bind the stable
repository and root identity, exact namespace/ref, actor and key, proposed
sequence, and expected/target immutable native commit IDs. Nothing here
grants credentials to shared packs.

The library exposes a canonical `Advertisement`, bounded untrusted wire
decoder, trusted per-ref grant and current state, and authenticated
`VerifiedTransition`. It does not modify a working copy, ref, object store or
retention graph. Existing immutable mounts and both native store formats are
unchanged; GC is not enabled.

## Wire format

All fields have a single representation; integers are unsigned big-endian.
No JSON, unordered maps, normalization, optional trailing fields, or unknown
versions are accepted.

| Field | Encoding |
|---|---|
| Signature domain and version | ASCII `SliceVCS/ref-advertisement/v1` plus one NUL byte |
| Stable repository ID | 32 bytes, nonzero |
| Stable logical root ID | 32 bytes, nonzero |
| Namespace | u16 length + restricted ASCII, 1–64 bytes |
| Ref name | u16 length + slash-separated restricted ASCII components, 1–256 bytes |
| Actor principal | u16 length + restricted ASCII, 1–128 bytes |
| OpenSSH signing-key fingerprint | u16 length + canonical `SHA256:` and 43 unpadded Base64 symbols |
| Sequence | u64, nonzero |
| Expected target | one byte, 0 absent or 1 followed by exact 64-byte native commit ID |
| New target | same representation; absent means delete |
| Detached signature | u16 length + OpenSSH signature bytes (1–4096) |

The signed bytes are precisely all fields preceding the signature length.
The decoder caps the complete envelope at 8192 bytes, rejects malformed
UTF-8, disallowed names, invalid lengths/tags, truncation, noncanonical
serialization, trailing data and unknown domains. A transition which does
not change the target is rejected. Repository/root identities must be
allocated through trusted repository configuration; these are not values
inferred from a peer's supplied content hash.

Use `sign_ssh_advertisement()` with a trusted absolute executable and key
path, or pass the canonical bytes returned by
`Advertisement::signing_bytes()` to the project's pinned Jujutsu
`SigningBackend`/OpenSSH SSH-signature backend and attach its detached
signature via `to_wire()`. The verifier checks the claimed key independently.
This intentionally reuses OpenSSH rather than
implementing cryptography or adding an unreviewed dependency. The pinned
backend uses SSH signature namespace `git`; the distinct signed SliceVCS
domain/version prevents treating ordinary signed commits as advertisements.
The fixture generates throwaway Ed25519 keys and checks the real verifier.

## Verification and replay

The receiver looks up a **trusted** grant binding exact repository, root,
namespace, ref, actor, and public-key SHA-256 fingerprint. It also obtains
authoritative current state for the same scope. Neither trusted value is
derived from the wire. An explicitly configured absolute `ssh-keygen` path,
trusted allowed-signers file, and optional trusted revocation list are used
with the pinned upstream `SshBackend` directly, not the upstream commit-ID
keyed signature cache. Only a `Good` verification with the exact actor and
fingerprint succeeds. Unknown, bad, unrecognized, revoked and failed
verification do not advance state. Signature checking precedes checks of
current sequence and expected target so a forged signature cannot obtain
the current ref state through those checks.

An incoming sequence must equal current sequence + 1 (checked addition),
and its expected target must match the current target. A replay or gap
cannot be accepted. Deletion preserves a sequence tombstone; recreating a
name does not reset sequence. Exact retries are rejected at this layer;
idempotent acknowledgement requires durable request/receipt state in #15.
Conflicting valid updates are only competing proposals until a publisher
commits one. A verified proposal retains the authenticated advertisement
and both previous and next state, so the future publisher can retain
authenticated identity alongside the transition in its audit record.

This implementation has no transport, persistent registry, durable sequence
store or transaction, authenticated fetch or chunk access, peer discovery,
network rate limits, key distribution, or closure verification. A receiver
must not fetch/reveal data or publish a ref merely because this function
returns a proposal. It must atomically compare both previous sequence and
target against current authoritative state and re-evaluate current policy
(including revocation), verify target and its reachable object closure under
that policy, enforce branch protections and commit audit information with
the resulting state. A rolled-back or lost sequence/tombstone defeats replay
protection, so the persistence/replication policy is a hard prerequisite.
Do not expose detailed internal errors to unauthenticated clients. Trust
grant lookup, timing/existence leakage, data confidentiality, and per-object
authorization remain #5/#8/#14 dependencies. Test-only structural
authenticator is private; the public verification API requires OpenSSH.

## Qualification

Run `cargo test --locked -p slicevcs --lib signed_refs` with the same pinned
Jujutsu/SliceFS workspaces used by the repository. The actual cryptographic
test runs on Unix (requires `/usr/bin/ssh-keygen`, OpenSSH with `-Y` support).
No ignored tests. Tests cover strict wire parsing, every truncated prefix,
unknown domain, malformed optional commit tags, replay/gap/stale target,
cross-scope rejection, sequence exhaustion, delete/recreate, and generated
Ed25519 SSH signatures including tamper, wrong allowed key, revocation and
unknown signer. Additional qualification needed: execute on pinned Mac Pro
runner, integrate with #15 conditional publication, prove durable replay
handling and current authorization, and adversarial transport testing.
