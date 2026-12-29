# Conditional local reference publication (first tranche of #15)

Status: implementation candidate. Linux CLI fixture and unit tests must run on
the pinned runner before merge. This is **not** a remotely authorized
publication protocol, protected-branch enforcement, or a writable FUSE feature.

## Interface

```sh
slicevcs ref-state release
# {"operation":"<full operation ID>","head":"<full native commit ID>"}
# For a new bookmark, "head":null.

slicevcs publish-ref release \
  --expected-operation "$OP" \
  --expected-head "$OLD" \
  --target "$NEW" \
  --request-id client-17-attempt-1
# {"status":"published","operation":"...","head":"...","request_id":"..."}
```

For creation, pass the literal `absent` as expected head. Use exact lowercase
native commit and operation IDs, not abbreviations, Git IDs or revsets.
Names use slash-separated ASCII components starting with alphanumeric
characters; remaining characters may be alphanumeric, dot, underscore or
hyphen (maximum 255 bytes). Request IDs are 1–128 ASCII alphanumeric, dot,
underscore or hyphen characters. Output is one JSON line; rejection returns a
nonzero exit code, with no success receipt.

The operation ID is deliberately a **repository-wide generation**, not only a
bookmark's current target. It prevents an ABA update after the ref has changed
away and back or been deleted/recreated. Any intervening publication, even to
another bookmark, requires a new state read and request. This is conservative;
a future per-ref generation can reduce unrelated contention.

## Race and failure semantics

1. Accept only the concrete Jujutsu `SimpleOpHeadsStore` and SliceFS content
   backend; reject unknown lock semantics and conflicted/multiple/missing
   heads. Read exactly one published operation while holding the existing
   upstream operation-head lock. No workspace snapshot or automatic merge.
2. Validate expected generation and old bookmark. Validate the target is an
   indexed immutable commit with a readable resolved root tree. For an
   existing bookmark require an ancestor or equal target (fast-forward only).
   This is not a full recursive content scrub.
3. Release the lock while staging the immutable native operation and its index.
   Record the request in operation metadata. Staging does **not** change the
   visible operation head or bookmark.
4. Reacquire the exact upstream lock and re-read the sole operation, compare
   generation and target, then update the operation-head store under the same
   lock. The upstream transaction's normal publish method is not called
   because it would acquire that lock a second time. Verify the sole persisted
   operation and receipt before acknowledging success. A losing competing
   client cannot publish its staged operation; the staged unreachable data
   remains, and GC stays disabled.
5. If the server response was lost after success, an identical request ID and
   arguments can return `already_published` while that publication is still the
   sole current operation. Reusing the current receipt's request ID with
   changed arguments is rejected. Later operations make an old retry stale;
   this tranche does not yet persist a global request-ID index across all
   generations.

## Boundaries and next gates

- Trusted local disk with working cross-process advisory file locks. The
  pinned upstream Unix lock uses flock, including lockfile replacement checks.
  There is no distributed lock guarantee, multi-tenant authorization or
  actor identity. Native Jujutsu CLI operations also take the upstream lock
  when publishing, **but** can stage an operation from a stale base and later
  publish a divergent operation. This conditional interface cannot guarantee
  exclusive policy enforcement against such unrestricted clients. A server
  must mediate *all* ref mutations and deny direct operation-store access.
- The upstream simple op-head store adds a new head file before removing old
  head files; it does not make the add/remove pair a power-loss-atomic
  transaction. If interruption leaves both old and new heads, these commands
  refuse to resolve or silently mutate them. Operator-controlled recovery and
  independently validated durability barriers are a separate gate. An I/O
  error during publication may leave an unknown outcome; callers must inspect
  state, not retry blindly.
- No force update, CAS delete or protected-branch exceptions. Metadata receipt
  is not a signed actor/reflog, and no retention/GC policy is changed.
- Scope for next iterations: per-ref epoch/tombstones, authenticated actor and
  policy (including denial/force/deletion), durable request ledger/lost-response
  retry across later operations, GC/ref deletion coordination, power-loss and
  process-kill injection, distributed conditional write semantics.

## Qualification

Run the new fixture against an exact locked build of SliceVCS:

```sh
BIN=/absolute/path/to/slicevcs WORKROOT=/isolated/scratch \
  bash tests/ref_publication.sh
```

The fixture creates native A→B→C commits with known payloads, creates a
bookmark, then launches competing processes advancing the same generation.
It asserts exactly one wins, stale/invalid/rewind attempts never mutate the
bookmark, an exact lost-response retry writes no new operation, independently
verifies the on-disk operation-head identity, verifies another ref publication
invalidates the old generation, and checks historical bytes remain readable.
It deliberately reintroduces the previous operation-head file to reproduce a
plausible interrupted publication state and verifies fail-closed behavior
without changing either head; this is not a full process-crash or power-loss
test. It also checks the ordinary dirty working copy stays unchanged.
Run existing native import, immutable projection and FUSE regression gates on
the same code before merging.
