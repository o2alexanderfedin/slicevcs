# Integrated product foundations — qualification candidate

This is a single review and qualification candidate for six complementary
drafts on the same develop base ae5a7356f55b94dadbc4ce9df09b10a665757055.
The integration commit retains all six exact source commits as merge parents.

| Draft | Integrated source |
| --- | --- |
| #43 | 986dc2ce32434b1a1c9c9c55104098e844a02d81 |
| #44 | 362318e702ff38f3f393050ed955daf352f34765 |
| #45 | 37dee63bbc7854aab05d7f054e1552e77f225489 |
| #46 | 7e801c7b4929dd7a4c6652806f78e9fcc5aef731 |
| #47 | efed58ec150f5b17e4545c03b9966e6554ca483d |
| #48 | 5538928388c2585e4fbcbee00600069bd551334d |

Only overlapping CLI, library exports and backend initialization were reconciled;
the independent source, design documents and test fixtures are preserved.
These changes are still experimental and do **not** constitute production
multi-tenant isolation, distributed synchronization, remote access policy,
writable FUSE, power-loss durability or GC.

In particular, shared pools deliberately use an exclusive lifetime lease.
Concurrent read-only mounts measured against standalone repositories do not
qualify parallel pooled openers. The local staged overlay and conditional
publication are separate from the transport-neutral signature/authorization
libraries. The integrated command path does not automatically enforce remote
ACLs. Native garbage collection and explicit operation history pruning remain
disabled.

## Required qualification on a locked build

Run the full Rust unit suite, including the library's authorization and real
OpenSSH Ed25519 signing tests (requires `/usr/bin/ssh-keygen`). Keep all
previous release/import/immutable FUSE regressions. Run each new fixture
in fresh isolated scratch, preserving all prior acceptance markers:

```bash
export BIN=/absolute/path/to/slicevcs
export WORKROOT=/isolated/scratch
mkdir -p "$WORKROOT"/{pool,writable,publication,retention,combined}
WORKROOT="$WORKROOT/pool" bash tests/multi_root_pool.sh
WORKROOT="$WORKROOT/writable" PACKED_TREES=0 REQUIRE_FUSE=1 bash tests/writable_projection.sh
WORKROOT="$WORKROOT/writable" PACKED_TREES=1 REQUIRE_FUSE=1 bash tests/writable_projection.sh
WORKROOT="$WORKROOT/publication" bash tests/ref_publication.sh
WORKROOT="$WORKROOT/retention" bash tests/retention_inventory.sh
WORKROOT="$WORKROOT/combined" bash tests/product_integration.sh
```

Expected markers:
- MULTIROOT_POOL_PASS
- WRITABLE_OVERLAY_CLI_PASS and WRITABLE_OVERLAY_READONLY_FUSE_PASS (both modes)
- REF_PUBLICATION_PASS
- RETENTION_INVENTORY_PASS
- PRODUCT_INTEGRATION_PASS

The final cross-feature fixture creates independent v5 and v6 repositories in
a shared trusted-local pool, stages a file through a writable projected
workspace, commits it, publishes an exact release bookmark by CAS, and refuses
a stale request. It opens actual immutable FUSE views of the resulting revision
and its ancestor, verifies prior bytes, refuses a second pooled backend opener
while the mount holds the lease, then verifies unchanged publication state.
It rejects a foreign commit publication in the second repository, audits both
independent DAGs and verifies GC refusal. This is not an authorization boundary:
direct raw-store access is still trusted. All destructive cleanup occurs only
inside the isolated fixture.
