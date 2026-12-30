# Product tranche 3: editor save and private pooled-stage publication

This draft integrates these exact parents directly on the second tranche:

| Contribution | Exact parent |
|---|---|
| Integrated product tranche 2 (#55) | `368eec0f9f43f6b7ca3f268d84a45c1f76bf0d11` |
| Same-directory regular-file rename and editor-style replacement (#59) | `d1319187644a4c6504e530736c4817634307b2ff` |
| Conditional private pooled-stage publication (#60) | `e52800f5a445d2debc63ed8b8b76388acc8efd12` |

The two branches have disjoint changed file sets. This integration takes
each changed blob verbatim, including #59's adjusted previous writable
callback fixture and #60's updated CLI, backend and reference publication
implementation. The existing #49 and #55 gates, native maintenance guard,
signed proposal library and pinned dependency manifests remain present.

## Qualification

Run the exact locked binary, all existing unit/release/#49 gates and the
durable proposal cross-process test documented in tranche 2. Then:

```sh
BIN=/absolute/path/to/exact/slicevcs WORKROOT=/isolated/scratch bash tests/product_tranche3.sh
```

The composed gate runs tranche 2 first: shared immutable mounts, simultaneous
private staging over an unchanged mounted immutable base, and the previous
writable FUSE callback fixtures for both tree formats. Same-directory rename
is now permitted; that previous fixture must reject a cross-directory move
without affecting either directory.

The new editor fixture runs on both legacy and packed tree formats:
write/fsync a temporary sibling, replace the regular target atomically,
preserve old open-descriptor bytes and reject stale writes, then commit and
replay old/new immutable revisions through actual FUSE. It unmounts the
ordinary immutable revision before opening an exclusive writable mount. It
does not prove simultaneous ordinary immutable/writable mounts.

The new pooled publication fixture runs both v5 and v6 members:
prepare separate private overlays bound to the same bookmark generation,
hold a shared immutable FUSE reader and reject exclusive publication promptly,
release that reader, publish a new child from one stage, reject the stale
second stage without moving the bookmark or discarding staged bytes, then
open prior/new immutable revisions concurrently and verify payloads,
executable bit, nested edits and removals.

Required markers: `PRODUCT_TRANCHE2_FUSE_PASS`;
`WRITABLE_FUSE_ATOMIC_RENAME_PASS` twice;
`POOLED_OVERLAY_PUBLICATION_PASS member=alpha` and
`POOLED_OVERLAY_PUBLICATION_PASS member=beta`;
`PRODUCT_TRANCHE3_FUSE_PASS`. Missing FUSE is a failure, not a skip.

## Boundaries

Same-directory regular-file rename is a bounded local writable workspace
operation, not a general POSIX rename implementation. Shared-base private
overlays remain CLI-staged; mounted shared-overlay writes and live readers
through exclusive publication are not claimed. Overlay publication requires
the concrete trusted-local operation-head CAS and an exclusive pool writer,
and rejects stale generation and target. It is not the durable signed-proposal
checkpoint, authenticated remote publication, cross-process live ACL authority,
or a power-loss-safe single boundary joining signed checkpoint and Jujutsu
op-head update. GC and history pruning remain disabled; no remote replication
or production tenant isolation is claimed. See individual feature designs for
the detailed failure semantics.
